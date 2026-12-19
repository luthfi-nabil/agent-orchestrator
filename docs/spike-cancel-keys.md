# Spike M23a-S01: Per-Provider Cancel Keys and Input-Clear (`Ctrl+U`)

Run 2026-12-18 by `m23a-be` (`AMN-73`) in an isolated scratch folder under `%TEMP%\am-spike-s01\work` via `am-term::PtySession` (`TERM=xterm-256color`, 40x120, parent Claude/API-key env vars stripped).

## Summary & `SPECS` Decisions

| Provider | CLI Version | Status | Verified Cancel Key | `cancel_verified` | Notes |
|---|---|---|---|---|---|
| `claude` | `2.1.352` (Claude Code) | Installed, logged in | `esc` (`0x1b`) | `true` (G4 + re-checked) | Single `Esc` 0.6 s after Enter cancels turn and restores prompt text to `❯ ...`; `Ctrl+U` (`0x15`) clears it cleanly. |
| `antigravity` (`agy`) | `1.6.0` | Installed, logged in | `esc` (`0x1b`) | `true` (G4 + re-checked) | Single `Esc` cancels mid-turn; 2x `Esc` at idle opens `Rewind Conversation`. `Ctrl+U` (`0x15`) clears input box cleanly. |
| `opencode` | `v2.3.2` (`oc mini`) | Installed, free model (`opencode/deepseek-v4.1-flash-free`) | `esc+esc` (two `0x1b` ~200 ms apart) | `true` | Single `Esc` only arms `Press esc again to interrupt` and does **not** stop the turn. Batched `0x1b 0x1b` in one write is ignored. Two `Esc` writes 200 ms apart interrupt in `<0.5 s` (`Step interrupted`). `Ctrl+C` exits (`Press ctrl+c again to exit`). |
| `opencode-go` | `v2.3.2` (`oc mini`) | Installed, free model (`opencode-go/subq-savant-1.4-free`) | `esc+esc` (two `0x1b` ~200 ms apart) | `true` | Same `opencode mini` binary and behavior as `opencode`. |
| `codex` | `0.172.0` (`codex-cli`) | Installed, ChatGPT login | `esc` (`0x1b`) | `true` | Single `Esc` interrupts in `<0.5 s` (`■ Conversation interrupted`). **2x `Esc` at idle opens `Browsing transcript ... ↵ rewind · esc back`**, so never double-press `Esc`. |
| `gemini` | `0.71.1` (`gemini-cli`) | Installed, login blocked | `esc` (default, unverified) | `false` | Sign-in rejected (`This client is no longer supported for Gemini Code Assist for individuals`). Cancel button stays **disabled by default**. |
| `cursor` (`cursor-agent`) | — | **Not installed** | `ctrl+c` (default, unverified) | `false` | Not installed on this PC. Cancel button stays **disabled by default**. |

## Detailed Probe Observations

### 1. `opencode` & `opencode-go` (`opencode v2.3.2`)
- **Busy marker:** `esc interrupt` on the bottom bar (`ctrl+x q 1 pending ... ctrl+p menu`). Note: idle bar shows `ctrl+p menu` (older versions showed `ctrl+p commands`).
- **Single `Esc` (`0x1b`) mid-turn:** Bottom bar changed to `Press esc again to interrupt`, and the turn kept generating tokens. Did **not** stop.
- **Batched `b"\x1b\x1b"` in one write:** Ignored (`esc interrupt` stayed on screen).
- **Two `Esc` writes 200 ms apart (`esc+esc`):** Within `0.5 s` printed `Step interrupted` and returned to idle prompt `┃` with `ctrl+p menu`.
- **Two `esc+esc` at idle:** No modal dialog opened; screen stayed cleanly at idle.
- **`Ctrl+C` (`0x03`) mid-turn:** Bottom bar showed `Press ctrl+c again to exit`; a second `Ctrl+C` exited the CLI process (`Session ... Continue opencode mini -s ...`). Never use `Ctrl+C` to cancel `opencode`.
- **`Ctrl+U` (`0x15`) on typed input:** Cleared `┃ hello leftover text` back to `┃ Ask anything, / for commands, @ for context…`.

### 2. `codex` (`codex-cli 0.172.0`)
- **Note on `TERM`:** With `TERM=dumb`, Codex blocks on `WARNING: TERM is set to "dumb"... Continue anyway? [y/N]:`. With `TERM=xterm-256color`, it starts normally.
- **Busy marker:** `• Starting MCP servers ... (0s • esc to interrupt)`.
- **Single `Esc` (`0x1b`) mid-turn:** Stopped in `<0.5 s`, printed `■ Conversation interrupted - use /feedback if something went wrong`, and returned to ready prompt `› Ask Codex to do anything` (`← for agents · ? for shortcuts`).
- **2x `Esc` at idle:** Opened transcript/rewind mode:
  `Browsing transcript · ↑↓/jk scroll · ←→/hl prompts · ctrl+t details · ↵ rewind · esc back`
  -> Added to `provider_screen::is_modal_dialog` so Cancel refuses if already in that view, and single-press guarantee protects against entering it.

### 3. `gemini` (`0.71.1`)
- Launch fails before any turn with:
  `Failed to sign in. Message: This client is no longer supported for Gemini Code Assist for individuals.`
- Stays `cancel_verified: false`.

### 4. `cursor-agent`
- `Get-Command cursor-agent` -> not installed on this PC.
- Stays `cancel_verified: false`.

### 5. `claude` (`2.1.352`) & `antigravity` (`1.6.0`) — `Esc` after Enter & `Ctrl+U`
- **`claude`:** Typing a prompt + Enter, then pressing `Esc` `0.6 s` later cancelled the turn and put `❯ Run: ping -n 10 127.0.0.1 then say DONE` back into the input box (`bypass permissions on`). Sending `Ctrl+U` (`0x15`) once cleared the box completely to bare `❯` (`ctrl+y to paste deleted text`).
- **`agy`:** Typing `hello leftover text` at ready `>` and sending `Ctrl+U` (`0x15`) once cleared the box completely back to bare `>`.
