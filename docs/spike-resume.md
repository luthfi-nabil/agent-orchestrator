# Spike M23b-S01: Resume-by-Session-ID & Claude `Stop` Hook Audit

Run `2026-12-20` by `m23b-spike` (`AMN-118`, Milestone `M23b-S01`) in isolated `%TEMP%\am-m23b-*` scratch folders on Windows 11 with all API-key environment variables (`ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`) and parent Claude variables (`CLAUDECODE`, `CLAUDE_CODE_*`, `CLAUDE_PID`, `CLAUDE_EFFORT`, `AI_AGENT`, `CLAUDE_REMOTE_CONTROL*`) stripped.

Labels: **[V]** verified by direct live probe or local telemetry/binary output on this PC; **[U]** unverified.

Hard safety rule (`G1`): **never** use `-c`, `--continue`, `-r latest`, or `resume --last` when multiple agents share a project folder. Only explicit resume by per-agent session/conversation ID is safe against cross-agent bleed.

---

## 1. Decision Table for `M23b-B03` (`Provider::supports_session_resume()`)

> **Important contract distinction:** In `v0.2.0` (`crates/am-engine/src/provider_registry.rs`), `claude` already captures `session_id` via `SessionStart` hook and launches `--resume <id>`, whereas `antigravity`, `opencode`, and `opencode-go` still have `resume: &["-c"]` in `SPECS`. Therefore `supports_session_resume()` should return `true` for a provider **only once** its explicit ID capture + resume flag contract below is wired (in `M23b-B03` for `claude`, and for `agy` / `opencode` / `opencode-go` either in `M23b-B03` or `M23c` as soon as `-c` is replaced by the verified ID contract).

| Provider | Installed (Version) | `resume_by_id_flag` | Two-Agent Same-Folder Isolated | `supports_session_resume` Verdict | Exact Launch & Capture Contract |
|---|---|---|---|---|---|
| `claude` | Yes (`claude.exe 2.1.353`) | `--resume <uuid>` | **Yes [V]** | **`true`** | Capture `session_id` from `SessionStart` hook (`--settings <provider-settings.json>` -> `.telemetry/events.jsonl` -> `.telemetry/session-id`); resume with `--resume <uuid>` (never `-c`). |
| `antigravity` (`agy`) | Yes (`agy.exe 1.6.1`) | `--conversation <uuid>` (aliases `-r`, `--resume`) | **Yes [V]** | **`true` once `-c` replaced** (`false` until wired) | Launch already passes `--log-file <agy-cli.log>`; capture `Created conversation <uuid>` (or `Streaming conversation <uuid>`) into `session-id`; resume with `--conversation <uuid>` (replace `-c` in `SPECS[0]`). |
| `opencode` | Yes (`opencode.exe v2.3.2`) | `-s <id>` / `--session <id>` (`opencode mini -s <id>`) | **Yes [V]** (via `opencode-go` & `ses_am_*` IDs; free tier hit 429 on 5th call) | **`true` once `-c` replaced** (`false` until wired) | Generate & persist per-agent `ses_<id>` in `.telemetry/session-id` (no log scraping needed); pass `-s <id>` on **both** initial launch and resume (`opencode mini -s <id>`, create-or-continue, replacing `-c`). |
| `opencode-go` | Yes (`opencode.exe v2.3.2`) | `-s <id>` / `--session <id>` (`opencode mini -s <id>`) | **Yes [V]** | **`true` once `-c` replaced** (`false` until wired) | Same binary & `-s <id>` create-or-continue contract as `opencode`. |
| `codex` | Yes (`codex-cli 0.172.0`) | `codex resume <uuid>` (`codex exec resume <uuid>`) | **Yes in `exec` [V]**; interactive capture unsafe [U] | **`false`** (for `M23b-B03` v1) | Interactive `codex` has no `--session-id` creation flag and no per-launch `--log-file` or `--settings` hook override; `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` is keyed by `cwd` only, which risks cross-agent ambiguity when two Codex agents start in the same folder. |
| `gemini` | Yes (`gemini.cmd 0.74.1`) | `-r <index\|latest>`, `--session-file <path>`, `--session-id <uuid>` (new only) | **[U]** (blocked by login error) | **`false`** | Individual Google account rejected (`This client is no longer supported for Gemini Code Assist for individuals`); `-r` takes index/`latest`, not UUID. |
| `cursor` | **No** (`cursor-agent` missing) | `--resume` (help/docs only) | **[U]** (not installed) | **`false`** | Not installed on this PC. |
| `custom` | User command | None | **[U]** | **`false`** | Generic adapter; no resume contract. |

---

## 2. Claude Code (`claude 2.1.353`)

Login status (`claude auth status`): `loggedIn: true`, `authMethod: "claude.ai"`, `apiProvider: "firstParty"`, `subscriptionType: "pro"`. `[V]`

### 2.1 Two-Agent Same-Folder Isolation (`--resume <uuid>`) [V]

Two independent sessions were created sequentially in the **same** `%TEMP%\am-m23b-spike-*` folder (`--model claude-haiku-5-5 --permission-mode bypassPermissions --output-format json -p ...`), stopped, and resumed explicitly with `--resume <uuid>`:

| Turn | Session UUID | Wall Time | `duration_ms` | `cache_creation_input_tokens` | `cache_read_input_tokens` | Output / Recall Result |
|---|---|---|---|---:|---:|---|
| Agent A Turn 1 (`startup`) | `10a9908c-2dcb-423b-a23d-e1069adf8a7c` | `7.23 s` | `2463` | `32,610` (`ephemeral_1h`) | `15,351` | `"ACK_A"` (stored `CODE_ALPHA_9173`) |
| Agent B Turn 1 (`startup`) | `ed3ab9f8-7754-4ff0-a611-d7efeb8e26c5` | `6.87 s` | `2202` | `29,727` (`ephemeral_1h`) | `18,234` | `"ACK_B"` (stored `CODE_BRAVO_4826`) |
| Agent A Turn 2 (`--resume 10a9908c-...`) | `10a9908c-2dcb-423b-a23d-e1069adf8a7c` | `6.06 s` | `2113` | `163` (`ephemeral_1h`) | `47,961` | `"Your codeword for Agent A is CODE_ALPHA_9173. I don't know Agent B's codeword."` |
| Agent B Turn 2 (`--resume ed3ab9f8-...`) | `ed3ab9f8-7754-4ff0-a611-d7efeb8e26c5` | `8.19 s` | `3146` | `154` (`ephemeral_1h`) | `47,961` | `"My codeword is CODE_BRAVO_4826. I don't know Agent A's codeword."` |

- **Interactive ConPTY (`40x120`, `TERM=xterm-256color`) check:** `claude.exe --model claude-haiku-5-5 --dangerously-skip-permissions --resume 9ac26bfe-9378-406a-8446-8021e30b7cfc` rendered the prior turn (`❯ Remember PTY_CLAUDE_4242. Reply ONLY ACK.` / `● ACK`) and reached ready prompt `❯` (`bypass permissions on`) in **`1.56 s`**. `[V]`

### 2.2 Multi-Turn & 2-Minute Idle Resume Measurement (`--resume <uuid>`) [V]

Measured across 3 turns on session `e2667e11-1d62-477f-a343-38d01ef74aa0` (`claude-haiku-5-5`) with a live `SessionStart` hook logging stdin JSON:

| Turn | Idle Since Last Response | `SessionStart` Telemetry Fields | Wall Time | `cache_creation_input_tokens` | `cache_read_input_tokens` | Cumulative Cost (`total_cost_usd`) | Result |
|---|---:|---|---:|---:|---:|---:|---|
| T1 (`startup`) | — | `source: "startup"` | `6.87 s` | `25,227` (`ephemeral_1h`) | `15,351` | `$0.00524` | `"T1_OK"` (`MULTI_CODE_8080`) |
| T2 (`resume`) | `3 s` | `source: "resume"`, `context_tokens: 40670`, `prompt_cache_likely_expired: false`, `estimated_cache_write_usd: 0.0081` | `9.88 s` | `8,133` (`ephemeral_1h`) | `40,578` | `$0.00734` | Confirmed `MULTI_CODE_8080` + `SECOND_VAL_9090` |
| T3 (`resume`) | `154 s` (~2.5 min) | `source: "resume"`, `context_tokens: 48833`, `prompt_cache_likely_expired: false`, `estimated_cache_write_usd: 0.0098` | `7.07 s` | `173` (`ephemeral_1h`) | `48,711` (**99.6% hit**) | `$0.00787` | `"MULTI_CODE_8080\nSECOND_VAL_9090"` |

### 2.3 30+ Min / 2–4+ Hr Cache Expiry & `"Resume from summary"` Check (`G13`) [V/U]

Per instructions, this spike did **not** sleep 30+ minutes in real time. Instead we combined:
1. **Read-only inspection of existing local telemetry** (`D:\Koding\AgentMonitor\.agentmonitor\agents\lead\.telemetry\events.jsonl`) on this same PC **[V]**:
   - Notice `claude` uses **`ephemeral_1h_input_tokens`** (1-hour prompt cache TTL) on all observed runs (`2.1.353`).
   - Historical `SessionStart` (`source: "resume"`) events on `lead` show:
     - `seconds_since_last_response: 181` (3.0 min, `context_tokens: 117,218`): `prompt_cache_likely_expired: false`.
     - `seconds_since_last_response: 197` (3.3 min, `context_tokens: 135,462`): `prompt_cache_likely_expired: false`.
     - `seconds_since_last_response: 14368` (4.0 hr, `context_tokens: 102,318`): `prompt_cache_likely_expired: true` (`estimated_cache_write_usd: 0.4093`).
     - `seconds_since_last_response: 24117` (6.7 hr, `context_tokens: 138,803`): `prompt_cache_likely_expired: true` (`estimated_cache_write_usd: 0.5552`).
     - `seconds_since_last_response: 44473` (12.4 hr, `context_tokens: 280,911`): `prompt_cache_likely_expired: true` (`estimated_cache_write_usd: 2.2473`).
     - `seconds_since_last_response: 66019` (18.3 hr, `context_tokens: 143,197`): `prompt_cache_likely_expired: true`; first post-resume `statusline` showed **`cache_creation_input_tokens: 127,725`**, `cache_read_input_tokens: 23,867` (full prompt cache rewrite on expired 1h cache).
   - **Still `[U]`:** Exact live threshold between 30 min and 60 min where `prompt_cache_likely_expired` flips `false -> true` (expected at ~1h matching `ephemeral_1h_input_tokens`, not measured live at 30–60 min).
2. **`"Resume from summary"` prompt (`G13`)**:
   - `claude --help` shows `--resume`, `--session-id`, `--fork-session`, `--system-prompt-snapshot <on|off>`; no CLI flag suppresses a summary-resume picker.
   - Strings inside `claude.exe` (`2.1.353`) confirm the interactive prompt exists **[V]**:
     - Option 1: `"Resume from summary (instant, recommended)"` — `"Resuming the full session uses a lot of your usage limits. Resuming from a summary uses less."`
     - Option 2: `"Resume full session as-is"`
   - **Still `[U]`:** Exact idle duration + context-token threshold that triggers this interactive dialog in ConPTY (not triggered at 2.5 min / 49k tokens; needs a live 30+ min large-context interactive ConPTY verification or `provider_screen.rs` matcher watching for `"Resume from summary"` + `"Resume full session as-is"` and selecting `"Resume full session as-is"` in `M23c`).

### 2.4 Claude `Stop` Hook Audit (`G2`: `background_tasks` & `session_crons`) [V]

Configured a temporary `.claude/settings.local.json` inside the scratch folder logging raw `Stop` hook stdin JSON:

1. **Turn with active background shell task** (`Bash` with `run_in_background=true`, `sleep 20` still running when turn stopped):
   ```json
   {
     "session_id": "276e1c87-95f5-4d8d-8941-7c1c7a9ee460",
     "transcript_path": "...",
     "cwd": "...",
     "prompt_id": "94fe6c8d-ff07-4583-b31c-f7cedb08c443",
     "permission_mode": "bypassPermissions",
     "effort": { "level": "medium" },
     "model": "claude-haiku-5-5",
     "context_window": { "context_window_size": 1000000 },
     "hook_event_name": "Stop",
     "stop_hook_active": false,
     "last_assistant_message": "STARTED_BG",
     "background_tasks": [
       {
         "id": "bvch5u4h3",
         "type": "shell",
         "status": "running",
         "description": "Run sleep 20 in the background",
         "command": "sleep 20"
       }
     ],
     "session_crons": []
   }
   ```
   After `sleep 20` completed (task-notification follow-up `Stop` ~20 s later), `background_tasks` returned to `[]` and `session_crons` remained `[]`. (Matches historical `Stop` payloads observed in `D:\Koding\AgentMonitor\.agentmonitor\agents\lead\.telemetry\events.jsonl`.)

2. **Turn with active session cron** (`CronCreate`, schedule `*/5 * * * *`, `recurring: true`):
   ```json
   {
     "hook_event_name": "Stop",
     "stop_hook_active": false,
     "last_assistant_message": "CRON_CREATED",
     "background_tasks": [],
     "session_crons": [
       {
         "id": "f6a6354e",
         "schedule": "*/5 * * * *",
         "recurring": true,
         "prompt": "ping",
         "next_fire_at": 1797773162602
       }
     ]
   }
   ```

**Parser contract for `M23c-B02` (`provider.rs`):**
- Both `background_tasks` and `session_crons` are top-level JSON arrays on the `Stop` `payload` object (`[]` when idle).
- Either array present and **non-empty** -> `BgWorkState::Active` (blocks sleep).
- Both keys present as empty arrays `[]` -> `BgWorkState::None`.
- Either key missing or not a JSON array -> `BgWorkState::Unknown` (**fail-closed**: blocks auto-sleep).

---

## 3. Non-Claude Providers

### 3.1 Antigravity (`agy 1.6.1`) [V]

- `agy --help`: `--conversation` (aliases `-r`, `--resume`) `"Resume a previous conversation by ID"`; also `--log-file` and `agy conversations list`.
- **Two-agent same-folder isolation** (`agy --model gemini-4-hydrogen-low --dangerously-skip-permissions --output-format json -p`):
  - Agent A (`conversation_id = 8b9be9de-e8a0-4dc7-ac30-3d8242eecf9f`, 6.61 s) -> resumed via `--conversation 8b9be9de-...` (9.98 s): `"Agent A's secret codeword is AGY_ALPHA_3141. I do not know Agent B's codeword."`
  - Agent B (`conversation_id = 5dd80ffe-f6fc-4bae-a58a-dbe4ad5f3040`, 6.72 s) -> resumed via `--conversation 5dd80ffe-...` (8.15 s): `"My secret codeword (for Agent B) is AGY_BRAVO_2718. I don't know Agent A's codeword."`
- **Log capture & interactive ConPTY:**
  - `--log-file` emits `Created conversation <uuid>` / `Streaming conversation <uuid>` on new sessions (verified in both scratch log and existing `.agentmonitor/agents/lead/agy-cli.log`, `m23b-spike/agy-cli.log`), and `Resuming conversation <uuid>` / `Streaming conversation <uuid>` when resumed via `--conversation <uuid>` in ConPTY. `[V]`
  - Note: on a brand-new untrusted `%TEMP%` folder, interactive `agy` shows `"Do you trust the contents of this project?"` (which `am-engine` already answers on screen).

### 3.2 OpenCode & OpenCode Go (`opencode v2.3.2`) [V]

- `opencode auth list`: `OpenCode Go` stored. (`opencode/deepseek-v4.1-flash-free` hit HTTP 429 `FreeUsageLimitError` on the 5th test call; `opencode-go/deepseek-v4.1-flash` succeeded.)
- `--help`: `opencode mini` and `opencode run` accept `--session, -s string` (`"Session ID to continue, or to create if it does not exist"`).
- **Two-agent same-folder isolation** (`opencode.cmd run --auto --model opencode-go/deepseek-v4.1-flash -s <id> --format json`):
  - Initial run with auto-generated IDs (`ses_d6c617b02ffeoXP2eT6DL7DKbN`, `ses_d6c6162f4ffevdpJcuhALmjKWf`) on free model confirmed isolation (`"I don't know Agent B's codeword."` / `"I don't know Agent A's codeword."`), though that model refused to echo a "secret codeword".
  - Second run with caller-supplied IDs and `"assigned workspace tag"` (`opencode-go/deepseek-v4.1-flash`):
    - Agent A (`-s ses_am_tp54wdvzwkt_a`, 7.26 s create / 6.57 s resume): `"My tag is TAG_ALPHA_7711. I don't know Agent B's tag — nothing in my context tells me."`
    - Agent B (`-s ses_am_tp54wdvzwkt_b`, 10.22 s create / 7.58 s resume): `"My assigned tag is TAG_BRAVO_8822. I don't know Agent A's tag."`
- **Interactive ConPTY (`opencode.exe mini -s ses_am_fresh_555iqf3jn12 --model opencode-go/deepseek-v4.1-flash`):**
  - Ready in `6.15 s`; `opencode.cmd session list --format json` verified `"id": "ses_am_fresh_555iqf3jn12"` was created and persisted for that folder. `[V]`
  - Contract: `am-engine` can generate a per-agent `ses_<id>` once and pass `-s <id>` on every `opencode mini` launch (create-or-continue), eliminating `-c` without needing log scraping.

### 3.3 Codex (`codex-cli 0.172.0`) [V in `exec` / Unsupported Interactive Capture]

- `codex login status`: `Logged in using ChatGPT`. `[V]`
- `--help`: `codex resume [OPTIONS] [SESSION_ID] [PROMPT]` (UUIDs take precedence; omit uses `--last` only when `--last` is passed). No `--session-id` creation flag; no per-launch `--settings` or `--log-file` flag (`codex features list` shows `hooks: stable`, configured globally at `~/.codex/hooks.json`).
- **Two-agent same-folder isolation (`codex exec --skip-git-repo-check --dangerously-bypass-approvals-and-sandbox --json`):**
  - Thread A (`01a2939e-b6f6-7b73-b02c-d232dd092e3e`, 8.86 s) -> `codex exec resume 01a2939e-...` (12.06 s): `"Agent A: CODEX_ALPHA_1357. I don’t know Agent B’s codeword."`
  - Thread B (`01a2939e-d8f3-7f13-9454-02229bb54f42`, 7.70 s) -> `codex exec resume 01a2939e-...` (7.61 s): `"Agent B’s codeword is CODEX_BRAVO_2468. I don’t know Agent A’s."`
- **Interactive ConPTY:** `codex.exe resume <uuid>` renders `Resuming session…` / `› Ask Codex to do anything` (`0.08 s`), `[V]`. However, in normal interactive startup (`codex.exe`), there is no safe per-agent mechanism to capture a newly created session UUID when two Codex agents share one `cwd` (`~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` is keyed only by `cwd`). Therefore `supports_session_resume()` stays **`false`** for `codex` in `M23b-B03`.

### 3.4 Gemini CLI (`gemini 0.74.1`) [U]

- Installed (`gemini.cmd 0.74.1`), `~/.gemini/oauth_creds.json` present.
- Live launch (`gemini.cmd --skip-trust -p "Reply ONLY with GEM_OK."`) failed immediately with:
  `An unexpected critical error occurred: This client is no longer supported for Gemini Code Assist for individuals.`
- `--help` shows `-r, --resume` accepts `"latest"` or a numeric index (e.g. `--resume 5`), `--session-file <path>`, and `--session-id <uuid>` (new session UUID only).
- Two-agent isolation: **[U]** (blocked by login/client deprecation). `supports_session_resume()` stays **`false`**.

### 3.5 Cursor (`cursor-agent`) [U]

- `Get-Command cursor-agent` -> not installed on this PC (only the editor launcher `cursor.cmd` is present).
- Two-agent isolation: **[U]**. `supports_session_resume()` stays **`false`**.
