# Spike M5-B00: guardrails facts from a real Claude Code (2.1.325)

Backend Developer (worker-m5-backend-2), 2026-11-15. Labels: **[V]** verified here by running it. Probe: `crates/am-engine/examples/m5_spike.rs` (one Haiku agent through the engine, real PTY, hooks and status line on). Raw records of the last run: kept in the session scratchpad (`spike5\spike-telemetry.jsonl`). Quota used: about 5 small Haiku sessions of 3 turns each (two runs used a stale binary and only repeated the first facts). No API key.

## 1. Which hook marks a failed tool [V]

A tool call that fails (Bash `ls /no-such-dir-zz`, exit code 2) fires **`PostToolUseFailure`**, and does **not** fire `PostToolUse`. A tool that succeeds fires `PostToolUse` as before.

`PostToolUseFailure` payload: `tool_name`, `tool_input`, `tool_use_id`, `error` (string, "Exit code 2\nls: cannot access ..."), `is_interrupt` (bool), `duration_ms`, `prompt_id`, `session_id`, `permission_mode`, `cwd`. A successful `PostToolUse` has `tool_response` (an object) and no `error`.

Before this spike the app registered no `PostToolUseFailure` hook, so failures were invisible (the old `is_error` check in `PostToolUse` never matched). Built: the hook is registered in `claude_settings_json` and parsed as `Telemetry::ToolDone { error: true }`. The storm rule counts these. An interrupt (`is_interrupt: true`, the user pressed Esc) is not counted as a failure.

## 2. Text typed during a turn: `join` [V]

Agent busy inside a Bash call (`python -c "time.sleep(30)"`). At +14 s the probe typed a sentence and Enter into the PTY. Result:
- `UserPromptSubmit` fired at once (06:42:55) while the turn was still running; no `Stop` came between.
- The running turn took it in: the final answer was `FINISHED MIDTURN-ZEBRA` (it contained the typed word). One `Stop` at the end of the turn.
- Nothing was lost and nothing was interrupted (the sleep ran to its end, `PostToolUse` after 30 s).

So for Claude Code `midTurnInput = join`: type the text and Enter while busy. Caveat: the "prompt" hook fires for the typed text, so the engine sees a second `UserPromptSubmit` inside one turn; the in-flight logic must treat it as proof of submit for the forced item and not as a new turn. Every other provider stays `interrupt` until it is probed.

## 3. Status-line token arithmetic [V]

`context_window.total_input_tokens` is **not cumulative**. It is the size of the **latest API call**: `input_tokens + cache_creation_input_tokens + cache_read_input_tokens` (record 1: 48 737 = 2 + 17 094 + 31 641; record 2: 69 707 = 2 + 20 970 + 48 735). `total_output_tokens` is likewise the output of the latest call and grows while that call streams (5, then 1 044, then a new call restarts at 5). `current_usage` carries the same four parts. Consequences:

- **Cache reads are inside `total_input_tokens`.** The figure the agent row shows today (`total_input + total_output`) is "tokens of the last call", a context size, not a total spent.
- **Counted tokens** (plan 3.9: output plus uncached input, no cache reads) must be summed over calls. Rule built in `budget.rs`: a call is identified by the triple (`input_tokens`, `cache_creation_input_tokens`, `cache_read_input_tokens`); when the triple changes, a new call started, add `input_tokens + cache_creation_input_tokens` once; add every growth of `output_tokens` inside the call. Repeated records of the same call add nothing.
- `/clear` resets the figures to 0 and starts a new triple.

## 4. Counted tokens of one real working day [V, local logs]

Source: this PC's own Claude Code session logs (`%USERPROFILE%\.claude\projects`), the last 24 hours, one entry per API call (duplicates removed), counted = `input + cache_creation + output`:

| Figure | Value |
|--------|-------|
| API calls, 60 sessions | 1 509 |
| Counted tokens, all sessions, 24 h | 9.8 million |
| Cache read tokens (not counted) | 225 million (96 % of everything) |
| Busiest 5 hours, whole PC | 3.88 million |
| Busiest 10 minutes, whole PC | 1.12 million |
| Per session, busiest 5 h: median / p90 / max | 141 k / 268 k / 440 k |
| Per session, busiest 10 min: median / p90 / max | 137 k / 233 k / 440 k |

The plan's draft numbers (floor 2 000 000 per 5 h, per agent 400 000, spend 80 000 per 10 minutes) would have paused ordinary work: the median session already passes 80 000 in ten minutes. Defaults chosen from the data (all settings):

| Setting | Draft | Now | Why |
|---------|-------|-----|-----|
| Floor budget per period | 2 000 000 | **4 000 000** | above the busiest 5 hours of the whole PC (3.88 M) |
| Per-agent budget per period | 400 000 | **600 000** | above the per-session maximum (440 k) |
| Spend rule, counted tokens in 10 minutes | 80 000 | **400 000** | above p90 (233 k), below the maximum burst a loop would show |

The Tester's criteria F8.1d and F8.2c use these figures.
