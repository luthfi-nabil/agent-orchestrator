# Spike M6: what each CLI does with text typed during a turn (Steer)

Planner (worker-m6-plan), 2026-11-15, card AMN-22. Labels: **[V]** verified here by running it, **[U]** not verified.
Probe: `crates\am-term\examples\spike_midturn.rs` (starts the CLI in a pseudo-terminal with a slow first prompt, waits for the busy marker, types a sentence and Enter, prints the screen). Run from PowerShell, not Git Bash.

```
$env:CARGO_TARGET_DIR = "<private target dir>"
cargo run -q -p am-term --example spike_midturn -- <empty folder> "esc to cancel" 100 agy --dangerously-skip-permissions --model gemini-3.8-flash-low -i "Use your shell tool to run this exact command: ping -n 25 127.0.0.1 Then answer with the single word FINISHED."
$env:SPIKE_ALTM = "1"   # second run: also press Alt+M one second after Enter
```

Quota used: 2 small `agy` sessions on Gemini 3.8 Flash (Low), 2 to 3 short turns each. 0 Claude turns (Claude Code was already probed in `spike-guardrails.md` section 2 on the same version, 2.1.325).

## 1. Result

| Provider | Version | Typed text + Enter while busy | Steer method | Label |
|----------|---------|-------------------------------|--------------|-------|
| `claude` | 2.1.325 | Taken into the running turn at once; `UserPromptSubmit` fires inside the turn; nothing is interrupted | `join`: type, Enter | V (`spike-guardrails.md` section 2) |
| `antigravity` (`agy`) | 1.5.9 | Accepted, but **held by the CLI in its own queue** until the running step ends | `join` with a send key: type, Enter, then **Alt+M** (`ESC m`) | V (below) |
| `opencode` | 2.1.3 | Accepted; shown as a held line under the running tool step, nothing interrupted; the final answer used it (`FINISHED MIDTURN-ZEBRA`) | `join`: type, Enter (no send key found) | V (M6-B04, DeepSeek V4.1 Flash Free) |
| `gemini` | 0.68.0 | Cannot run: login refused by Google on this PC | `interrupt` | U |
| `codex`, `cursor` | not installed | Not probed | `interrupt` | U |
| `custom` | | | setting, default `interrupt` | n/a |

## 2. Antigravity in detail [V]

Run 1 (type and Enter only), agent busy inside a shell command:
- The text was not lost and nothing was interrupted. The screen showed it as a held line above the input box:
  `▸ Also say the word MIDTURN-ZEBRA in your final answer. (alt+m to send immediately)`
- The bottom line changed from `esc to cancel` to `Press up to edit queued messages`.
- The held text went to the agent only after the running step ended (between 10 and 20 s later), as a new `> ` line in the transcript. Final answer: `FINISHED MIDTURN-ZEBRA`.

Run 2 (type, Enter, Alt+M one second later):
- Within 3 s the held line showed `⎿  Sending to agent...`; within 10 s the text was a `> ` line in the transcript and the agent was answering it, while the shell command kept running (`1 task(s)`). Nothing was cancelled.

Consequences for the build:
1. `agy` is `midTurnInput = join` with a new capability value `midTurnSendKey = "\u001bm"` (Alt+M), sent about one second after Enter. Without the key the text still arrives, only later.
2. **Busy marker gap.** While a held line is on screen the bottom line no longer shows `esc to cancel`. The screen classifier must also treat `Press up to edit queued messages`, or a spinner line (`Generating...`, `Running command...`, `Working...`), as busy; otherwise the agent looks idle in the middle of a turn.
3. Proof of submit for a Steer on `agy`: the held line shows `Sending to agent...`, or the text appears as a `> ` line in the transcript.
4. A trust dialog still appears in a new folder with `--dangerously-skip-permissions` (`Do you trust the contents of this project?`); Enter answers it (already handled, F15.6).

## 3. Not verified

- What Alt+M does when `agy` waits at a permission prompt (the app does not type there anyway, F15.5).
- Bracketed paste into `agy` while busy (the probe typed plain bytes).
- Whether `agy` in the first run delivered the held text at the end of the turn or at the end of the tool step: the model moved the command to the background, so both ended close together.
- `opencode`, `gemini`, `codex`, `cursor`: all stay `interrupt` until probed (task M6-B04 probes `opencode` on a free model).

## 4. opencode probe (M6-B04, 2026-11-15) [V]

`opencode --auto --prompt "...ping -n 30..."`, DeepSeek V4.1 Flash Free (no quota). Busy marker `esc interrupt` stayed on screen all turn. Text typed 6 s into the shell step appeared as a held line (`Also say the word MIDTURN-ZEBRA in your final answer.`) under the tool output; no key was needed and nothing was cancelled; the model answered `FINISHED MIDTURN-ZEBRA` after the step. So `midTurnInput = join`, empty `midTurnSendKey`. Not verified: that the held line counts as proof of submit on screen (the engine's screen proof applies; if it does not, the item fails after 2 tries, then the setting can be switched back to `interrupt` on the Providers screen).
