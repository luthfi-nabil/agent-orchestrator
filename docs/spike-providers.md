# Spike M2-B08: provider CLIs (agy, gemini, opencode, codex, cursor-agent)

Backend Developer (providers), 2026-11-12. Windows 11, PTY through `am-term` (ConPTY). Probe tool: `crates/am-engine/examples/spike_provider.rs` (starts a CLI in a PTY, dumps the screen, optionally types text and Enter).

Quota spent: one one-line turn on `agy`, one attempted on `gemini` (blocked before any turn), two on `opencode` (free model). Nothing else ran a model.

Labels: **[V]** verified here by running it. **[H]** read from the CLI's own `--help` or config files here. **[U]** unverified (not installed, or not tried).

## 1. Answer to the Antigravity empty `done` (7 s, no work)

**Cause found: a folder-trust dialog.** The first time `agy` starts in a folder it has not seen, it stops on a full-screen question before anything else:

```
Accessing workspace: <folder>
Do you trust the contents of this project?
> Yes, I trust this folder
  No, exit
```

[V] In that state the launch prompt (`-i`) is held, and any text typed into the PTY goes to the dialog, not to the model. The reference floor starts every temp in a fresh worktree or agent folder, so each Antigravity temp hits the dialog; it saw a typed 627-character start text with no proof of submit (log: `proof: none`), and the agent then had nothing to work on. This matches the evidence in `research-subscriptions.md` section 2.5 (still [I] for what the reference app did, since its code is closed).

What I verified:
1. `agy --dangerously-skip-permissions -i "<prompt>"` in a new folder: screen stops at the trust dialog (2107 bytes of output, no model call). [V] The skip-permission flag does **not** skip this dialog. [V]
2. After answering the dialog (Enter on the default "Yes, I trust this folder"), the `-i` prompt is shown in the history and answered in the same session (`ZX-4417` came back). [V]
3. The answer is remembered: the folder is added to `trustedWorkspaces` in `~/.gemini/antigravity-cli/settings.json`; a second start in the same folder shows no dialog. [V]

Fix in Agent Monitor (built in M2-B10/B11):
- Screen detection of the dialog (`TrustPrompt`, marker `Do you trust the contents of this project`).
- The engine answers it with Enter once per folder (default "Yes"), logs `trust-accepted`, and only then counts the brief as pending. A setting can turn the auto-answer off (the row then shows "waiting for folder trust").
- The brief-delivery check (one-time code) catches any case this misses: no proof in 60 s means one retry, then `brief unconfirmed`.

## 2. How `agy` takes a first prompt

| Fact | Result |
|------|--------|
| Interactive first prompt | `-i <text>` or `--prompt-interactive <text>`: runs the prompt, then stays interactive. [V] |
| `-p`, `--print`, `--prompt` | **All three are print mode** (run one prompt, print, exit). `--prompt` is an alias of `--print`, not of `-i`. [H] Using it for a permanent agent ends the process after one turn: a second possible reason for an "empty done". Never use these for agents. |
| Long prompt | Passed as one argument. A brief longer than 2000 characters is written to `agents\<id>\brief.md` and the launch prompt says "read this file". (Same rule for all providers.) |
| Typing later | Plain typing, then `\r` (Enter). The prompt was accepted and answered. [V] (bracketed paste not tested) |
| Permission flag | `--dangerously-skip-permissions`; also `--mode accept-edits\|auto\|plan`. [H] |
| Model | `--model <id>`; ids from `agy models`, for example `gemini-4-argon-medium`, `claude-opus-5-5-medium`, `claude-sonnet-5-5-medium`. [V] |
| Resume | `-c` (most recent), `--conversation <id>`. [H] |
| Extra dirs | `--add-dir <dir>` (repeatable). [H] |
| `--settings` | JSON object or file, session only. **Does not accept `hooks`**: `Error: --settings: unknown setting "hooks"`. [V] |
| Hooks | Only global: `~/.gemini/config/hooks.json`, entries per name with events `PreToolUse`, `PostToolUse`, `PreInvocation`, `PostInvocation`, `Stop`. [H] (Payload fields not tried.) Writing a global file would affect the user's other `agy` use, so M2 uses **screen detection only** for agy. Revisit later. |
| Screen when idle | Header with version and model, a line of `-`, an empty `>` input row, then `? for shortcuts` and the model name at the bottom. [V] |
| Login check | `agy models` prints the model list and exits 0 when signed in (needs network). Not signed in: [U, not tried]. [V for the signed-in case] |
| Tokens, cost, context % | Not shown on screen in the footer. **n/a**. [V] |
| Busy marker | Footer shows `esc to cancel` (left) and the body shows `Generating...` while a turn runs. [V] |
| Permission prompt text | Not captured (skip flag was on). [U] Markers in the code are best guesses. |

## 3. `gemini` (0.46.0)

| Fact | Result |
|------|--------|
| First prompt | `-i <text>` (`--prompt-interactive`) runs it and continues interactively; `-p` is headless. Positional `query` also exists. [H] |
| Permission flag | `--approval-mode yolo` (or `-y`); also `default`, `auto_edit`, `plan`. [H] |
| Folder trust | `--skip-trust` trusts the workspace for the session. [H] Use it so no trust dialog appears. |
| Model | `-m <model>`. [H] |
| Resume | `-r latest` or index, `--session-id <uuid>`. [H] |
| Windows launch | npm shim `gemini.cmd`; through `cmd.exe /c gemini ...` it starts. [V] |
| Hooks | `gemini hooks` only has `migrate` (Claude to Gemini). The hook config format was not tried. [U] |
| **Login on this PC** | **Blocked.** The CLI auto-updated on first start, then showed `How would you like to authenticate for this project?` with `Failed to sign in. Message: This client is no longer supported for Gemini Code Assist for individuals. To continue using Gemini, please migrate to the Antigravity suite of products`. [V] No model turn ran. Stored creds (`~/.gemini/oauth_creds.json`) exist but are not accepted. So on this PC `gemini` counts as **not logged in**. |
| Login check | No status subcommand. Check: creds file present, then the screen marker `How would you like to authenticate` or `Failed to sign in` after a start means `not logged in`. [V for the screen marker] |
| Idle / permission markers | Not reached. Best guesses from Gemini CLI's documented UI (`Type your message or @path`, `Allow once`, `Allow for this session`). [U] |
| Tokens, cost | `n/a` (the CLI prints a session summary only on exit). [U] |

## 4. `opencode` (v2.1.3)

| Fact | Result |
|------|--------|
| First prompt | `--prompt <text>` starts the TUI and runs it in the same session. [V] (`opencode run` is headless.) |
| Permission flag | `--auto` (auto-approves permissions not explicitly denied). [H] Footer shows `Build auto`. [V] |
| Model | Listed by `opencode models`. Free models need no account, for example `opencode/deepseek-v4.1-flash-free` (the default answered in 1 to 3 s). [V] |
| Typing later | Plain typing, then `\r`: accepted and answered. [V] |
| Resume | `-c`, `-s <id>`. [H] |
| Login | `opencode auth list` prints `No authenticated integrations` here, yet the free models work. So **no login is required for free models**; paid providers need `opencode auth login`. Check: `opencode models` exits 0 (ok); `auth list` shown to the user as information only. [V] |
| Idle screen | Footer line with the folder, `8.1K (4%)` (tokens and context % of the model window) and `ctrl+p commands`; an empty input box. The last turn's footer line shows time and speed: `Build . DeepSeek V4.1 Flash Free . 3.1s . 1.9 tok/s`. [V] These are the only figures seen. Tokens and context % can be read from the screen. [V that they appear; scraping is best effort] |
| Busy marker | Bottom line shows `esc interrupt` with a progress bar while a turn runs. [V] |
| Permission prompt text | Not captured (`--auto` was on). Best guess: `Permission required` with `Allow once`/`Allow always`. [U] |
| Writes files | With `--auto` the agent wrote the `.ack` file with the code at once. [V] |
| Hooks | None found. [U] |

## 5. `codex` and `cursor-agent` (not installed here)

All **[U]**; written from the CLIs' public documentation and checked again when the user installs them.

| | `codex` | `cursor-agent` |
|-|---------|----------------|
| Command | `codex` | `cursor-agent` (the `cursor` on this PC's PATH is the editor launcher, not this) |
| First prompt | positional argument starts the interactive UI with that prompt | positional argument, interactive |
| Permission flag | `--dangerously-bypass-approvals-and-sandbox`; softer: `--ask-for-approval never` with `--sandbox` | `--force` (also `--yolo` in some builds) |
| Resume | `codex resume [--last]` | `--resume [chatId]` |
| Login check | `codex login status` (exit code) | `cursor-agent status` |
| Typing | plain typing then Enter, bracketed paste is supported | same |
| Tokens | status line `%` of context left on screen | n/a |

## 6. Per-provider summary used by the code

| Provider | Brief at launch | Typing | Hooks | Tokens | Login check | Verified |
|----------|-----------------|--------|-------|--------|-------------|----------|
| claude | `--append-system-prompt-file` (+ typed first prompt) | bracketed paste | yes (`--settings`) | status line | `claude auth status` JSON | V (earlier spike) |
| antigravity | `-i <prompt or read-brief.md>` | plain + CR | no (global only) | n/a | `agy models` | V |
| gemini | `--skip-trust -i <prompt>` | plain + CR (U) | no | n/a | creds file + screen marker | partly (blocked) |
| opencode | `--prompt <prompt>` | plain + CR | no | screen footer | `opencode models` | V |
| codex | positional | plain + CR | no | n/a | `codex login status` | U |
| cursor | positional | plain + CR | no | n/a | `cursor-agent status` | U |
| custom | none | plain + CR | no | n/a | none | n/a |

## 7. End-to-end check of the adapters (`examples/provider_live.rs`)

Run through the registry: login check, launch with the one-time-code brief, trust dialog answered once, brief proof, busy marker.

| Provider | Login check | Launch brief | Trust dialog | Brief proof | Busy marker |
|----------|-------------|--------------|--------------|-------------|-------------|
| antigravity | `agy models`: logged in, 3.2 s | `-i`: received | answered with Enter, 0 s | by screen, 3 s | `esc to cancel` seen, classified `Busy` |
| opencode | `opencode models`: ok, 1 s | `--prompt`: received | none | by screen, 2 s; ack file also written with the code | `esc interrupt` seen, classified `Busy` |
| gemini | blocked by Google (section 3) | not run | not run | not run | not run |

## 8. Not verified

- Permission-prompt text of `agy`, `gemini`, `opencode`; busy marker of `gemini` (guesses in `provider_screen.rs`).
- `agy` not-signed-in output; `gemini` after a successful login; hook payloads for `agy` global hooks.
- Bracketed paste into `agy`, `gemini`, `opencode`.
- Everything about `codex` and `cursor-agent`.
- Whether `gemini` can start from a different working folder with the same block (account-level, so assumed yes).
