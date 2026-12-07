# Spike M1-B02: Claude Code in a PTY (Windows)

Run 2026-11-12 by Backend Developer against Claude Code **2.1.322** (`claude` is an npm `.cmd` shim in `%APPDATA%\npm`), model `haiku`, Windows 11, `portable-pty` 0.9 (ConPTY). Harness: `crates/am-term/examples/spike_claude.rs`.
Plan file name was `spike-claude-cli.md`; the dispatch named this file, so the plan reference should be read as this one.

## Verified

| Item | Result |
|------|--------|
| Start in a PTY | `cmd.exe /c claude --model haiku --settings <file>` in a `portable-pty` session works. The UI draws correctly into the `vt100` grid (banner, prompt box, status line). A `.cmd` shim must go through `cmd.exe /c` (plan 3.1 confirmed). |
| `--settings <file-or-json>` | Exists (`claude --help`). It is additive: user settings still load. Hooks and `statusLine` in the file are honoured. |
| Flags in the plan | `--model`, `--add-dir`, `--append-system-prompt`, `--permission-mode`, `-c/--continue`, `--session-id` all listed in `--help`. Exercised live by the engine end-to-end run (`crates/am-engine/examples/e2e_claude.rs`): `--model claude-haiku-5-5`, `--add-dir` (twice), `--append-system-prompt-file <file>` (used instead of `--append-system-prompt` to avoid Windows quoting of multi-line text), `--settings`, and `--resume <session id>`. |
| Restart survival | `SessionStart` gives `session_id`; the engine saves it to `agents\<id>\.telemetry\session-id` and restarts with `--resume <id>` (fallback `-c`). Verified: after closing and reopening the folder the terminal shows the earlier conversation. |
| `.cmd` shim | The npm `claude.cmd` wraps `claude.exe`; the engine launches the `.exe` directly (no `cmd /c`), so arguments with spaces need no double quoting. |
| Engine end to end | Real Claude (haiku) through the engine: start brief runs (active then idle), status line gives model, tokens, cost, context %; a user message wakes the agent, the wake text is printed in full and the file moves to `inbox\.done` after the turn; `/clear` resets the numbers and re-runs the start brief. |
| Typing a prompt | Text written as raw bytes, then a **separate** `\r` write, submits the prompt. |
| `/clear` | Injected as one bracketed paste (`ESC[200~/clear ESC[201~`), then `\r` after 150 ms: works. Conversation resets, a new `session_id` starts, hook `SessionStart` fires with `"source":"clear"`. |
| Terminal queries | `am-term` answers `ESC[6n` and `ESC[c` itself (ConPTY asks for the cursor position at start; unanswered, output can stall). |

### Hook events (stdin JSON, verified)

Every payload has: `session_id`, `transcript_path`, `cwd`, `hook_event_name`. Extra fields seen:

| Event | Extra fields |
|-------|--------------|
| `SessionStart` | `source` (`startup` or `clear`), `model` (full id, e.g. `claude-haiku-5-5`) |
| `UserPromptSubmit` | `prompt_id`, `permission_mode`, `prompt` |
| `PreToolUse` | `prompt_id`, `permission_mode`, `effort.level`, `tool_name`, `tool_input` (object), `tool_use_id` |
| `PostToolUse` | same as PreToolUse plus `tool_response` (object; for Bash `stdout`, `stderr`) |
| `Stop` | `prompt_id`, `stop_hook_active`, `last_assistant_message`, `background_tasks`, `session_crons` |

Mapping used by the adapter: `UserPromptSubmit` -> active; `Stop` -> idle; `PreToolUse.tool_name` -> `lastTool`; `SessionStart` -> note the model and a new session.
PreToolUse/PostToolUse/Stop were verified in `-p` (print) mode with a real tool call; SessionStart/UserPromptSubmit/Stop were verified in the interactive PTY run. Tool events were not re-run in the interactive session (same hook engine; low risk).

### Status line (stdin JSON, verified in the interactive PTY run)

The configured `statusLine` command is run after each state change and receives:

```
session_id, cwd, model.{id, display_name}, workspace.{current_dir, project_dir, added_dirs},
version, output_style.name, effort.level, fast_mode, thinking.enabled, exceeds_200k_tokens,
cost.{total_cost_usd, total_duration_ms, total_api_duration_ms, total_lines_added, total_lines_removed},
context_window.{total_input_tokens, total_output_tokens, context_window_size,
                current_usage{input_tokens, output_tokens, cache_creation_input_tokens, cache_read_input_tokens},
                used_percentage, remaining_percentage},
prompt_cache{...}, session_name,
rate_limits.five_hour.{used_percentage, resets_at}, rate_limits.seven_day.{used_percentage, resets_at}   (after the first reply)
```

So: **tokens** = `context_window.total_input_tokens + total_output_tokens`, **cost** = `cost.total_cost_usd` (the CLI's own estimate), **context %** = `context_window.used_percentage` (null before the first reply). `rate_limits.*.used_percentage` gives the provider quota, usable for the "stop at 90%" rule.
The command's stdout is shown as the status line text; printing nothing is fine.
After `/clear` the figures reset to 0 (new session).

## Findings that change the plan

1. **Strip inherited Claude env vars** when spawning a child CLI. The spike was launched from inside another Claude session; the child showed "Transcript saving is off — inherited CLAUDE_CODE_CHILD_SESSION marker". The engine must remove `CLAUDECODE`, `CLAUDE_CODE_*`, `CLAUDE_PID`, `CLAUDE_EFFORT`, `AI_AGENT`, `CLAUDE_REMOTE_CONTROL_*` from the child environment before adding `AGENT_ID` and friends.
2. **Hook helper must not be a `.js` file next to a `package.json` with `"type":"module"`** (hit `require is not defined`). The real helper is the app's own binary (`agent-monitor hook <event>`), so this only matters for the spike script.
3. A hook command that exits non-zero shows an error in the log but does not stop the session. The helper must still exit 0 on bad input.
4. The default permission mode shown in the TUI footer on this machine is `auto`; the plan's `--permission-mode` values should be taken from `claude --help` at build time, not hard-coded (the hook reports `permission_mode`).

## Not verified

- **Antigravity**: the command is unknown (plan A2); not tried. The generic adapter is used.
- `-c/--continue` (the fallback when no session id was saved): not exercised; `--resume <id>` was.
- Permission prompts: with permission mode `Ask`, a tool prompt keeps the agent `active` until the user answers in the terminal pane (seen once in the end-to-end runs; expected). `--permission-mode` values other than `acceptEdits`/`bypassPermissions` were not tried.
- Hook timing under heavy parallel tool use; `PostToolUse` `tool_response` shape for tools other than Bash.
- First-run screens (trust-folder prompt, login) in a fresh folder: the spike folder was already trusted. The app should show the terminal so the user can answer them.
- macOS/Linux.
