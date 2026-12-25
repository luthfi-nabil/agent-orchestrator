# Remote Control Bots (Connections) — M28 / v0.2.3

Agent Monitor supports remote status checks and prompt submission over **Direct Messages only** on **Telegram**, **Discord**, and **Slack**.

> **Verification status:** All offline acceptance criteria (AC-1.1 through AC-7.3), security review checks, and offline gates are **PASS (offline)** and **MERGE-READY** using fake/loopback transports, isolated app data, and a real `cmd.exe` PTY (`docs/test-report-m28.md`, `docs/review-m28.md`). **User-only live platform verification** against real Telegram, Discord, and Slack accounts is **pending** (see [User-only live verification checklist](#user-only-live-verification-checklist)).

---

## 1. Architecture & Security Boundary

- **In-process runtime (L1):** Bots run inside `am-engine` (`crates/am-engine/src/bots/`), not in a separate Windows service. `BotHub` spawns a `bot-storage` thread (single owner of state and credentials) and a `bot-network` Tokio `current_thread` runtime for async adapters.
- **Outbound-only transport:** No new listening port or inbound socket is opened. Adapters disable HTTP redirects and ambient proxies, and restrict Discord Gateway and Slack Socket Mode reconnect URLs to `wss://` on official platform hostnames.
- **Credential storage & AMN-205 disclosure (L2):** Credentials are entered in masked Iced fields (`plain_input(...).secure(true)`, excluded from undo history) and wrapped in `BotSecret` (redacted `Debug`, zeroed on `Drop`). They are stored via `SecretStore` under `bot/{platform}/{id}/{token|app}` and `bot/local/{hash}/hmac`, separate from `AppState.secret_names`, and are unreachable from `am-helper`, agent environments, logs, or replies.
  - **Known limitation (AMN-205):** On Windows, `SecretStore` uses Windows Credential Manager, which follows the user's logon session. Another program running under the same Windows user account can deliberately read Credential Manager entries. The `Arc<dyn SecretStore>` trait boundary is preserved for future service isolation.
- **Sealed storage & audit (L3):** `%APPDATA%\AgentMonitor\bots\connections.json` stores cards, grants, cursors, replay `seen` keys, sessions, and reply routes wrapped in `Signed { version: 1, state, mac }` with HMAC-SHA256 (`subtle::ConstantTimeEq`). Tampered, corrupt, or future-version files fail closed (`Invalid bot storage`). `audit.jsonl` (1 MiB rotating, 3 backups) records every admission and rejection before replies; audit write failure halts admission.
- **Zero-work local commands vs. queue submissions:** Read commands (`/projects`, `/use`, `/agents`, `/agent`, `/board`, `/limits`, `/usage`, `/queue`, `/help`) and `/cancel` read a RAM snapshot (`Bridge`) and produce zero queue, job, or PTY writes. Operator write commands (`/send`, `/ask`, `/summary`) enqueue `QueueItem::prompt(QueueSource::User, wrapped)` with `Delivery::Idle` (never `Steer`, `top`, or permission-prompt bypass).

---

## 2. Platform Setup, Scopes & Removal

All three cards start **Off** with zero network traffic. Credentials can be tested with **Test connection** without enabling the bot or registering commands.

### Telegram (Long Polling)
- **Create:** Use `@BotFather` (`/newbot`) to obtain a bot token.
- **Scopes & settings:** Private chats only; no group permissions needed. Remove any existing webhook (`deleteWebhook`) and stop other pollers (`409` conflict stops retries).
- **Phone verification:** Telegram supports an optional one-use `request_contact` challenge ("Share my own contact" in private chat) paired with local desktop ID confirmation.

### Discord (Gateway + Slash Commands)
- **Create:** In the Discord Developer Portal, copy the **Application ID** (public) and reset/copy the **Bot Token**.
- **Scopes & intents:** Install with `bot` and `applications.commands`. Allow bot DMs (`BOT_DM` context `1`). Leave elevated permissions and privileged intents off.
- **Phone verification:** Disabled (`Discord bots cannot read phone numbers.`).

### Slack (Socket Mode + Slash Commands)
- **Create:** Create a Slack app for a single workspace. Enable **Socket Mode**, **Interactivity**, and **App Home → Messages Tab** (allow users to send slash commands and messages).
- **Tokens & scopes:**
  - App-level token (`xapp-...`): `connections:write`.
  - Bot token (`xoxb-...`): `commands`, `im:read`, `chat:write`, `users:read`.
- **Slash commands:** Register `/am` and the individual slash commands (`/projects`, `/use`, `/agents`, `/agent`, `/board`, `/limits`, `/usage`, `/queue`, `/send`, `/ask`, `/summary`, `/cancel`, `/help`). Reinstall the app to the workspace after any scope change. Use `/am <verb> <args>` (e.g., `/am help`) when a workspace command name collides with another app.
- **L4 Live-Receipt Freshness & Reconnect Note:** Per Lead Amendment L4, Slack does **not** open a "Working…" modal (`views.open`). Slash commands received over the live Socket Mode WebSocket are stamped as fresh at receipt and deduplicated by `envelope_id` plus invocation fingerprint (`team:trigger`). Per official Slack Socket Mode behavior, Slack may replay unacknowledged or disconnect-boundary events after a reconnect; the 48-hour persisted `seen` deduplication table and 300-second age window prevent duplicate execution.
- **Phone verification:** Disabled (`A profile phone does not prove ownership.`).

### Replacement & Removal
- **Replace:** Click **Replace** on a configured card to stage new credentials. Saving invalidates the previous runtime generation (`fence`), aborts in-flight work for the old generation, and revalidates bot identity (a different bot/team resets grants).
- **Disable all:** Immediately fences all platforms, persists **Off**, drops pending responses, and closes transports (already-queued local prompts remain on the floor).
- **Remove:** Disconnects the platform, deletes saved credential slots (both bot and app tokens on Slack) and scoped state, and surfaces any deletion failure until retried.

---

## 3. Allow-List, Privacy & Operator Risk

- **DM-only & empty allow-list:** Group chats, channels, guilds, MPIMs, shared channels, forwards, edits, and bots are rejected and audited. An empty allow-list rejects all commands, including `/help`. Unknown senders receive `"Not authorized. Your user ID is {id}."` at most once per rolling hour (persisted across restarts).
- **Identity binding:**
  - **User ID (recommended):** Exact immutable platform ID. Survives username renames.
  - **Username:** First command creates a 5-minute pending desktop candidate with the observed ID and rejects the command. Confirming locks that handle to the confirmed ID; a different ID later using that handle is denied as `"Owner changed · Access denied"`.
  - **Telegram Phone:** Requires a fresh one-use `(sender, dm)` self-contact challenge (`contact.user_id == from.id`, not forwarded) plus local ID confirmation.
- **Roles:**
  - **View:** Read-only access to permitted projects (`/projects`, `/use`, `/agents`, `/agent`, `/board`, `/limits`, `/usage`, `/queue`, `/help`).
  - **Operator:** Adds `/send`, `/ask`, `/summary`, `/cancel`. Requires checking `"I accept this risk"` before saving.
- **Operator risk:** Operators can queue prompts for agents that run with **skip-permissions** enabled, allowing those agents to run tools without further local confirmation.
- **Privacy & uptime:**
  - Platform servers (Telegram, Discord, Slack) can see project names, card titles, and agent answers sent through them.
  - Telegram bot chats are **not** end-to-end encrypted.
  - The host Windows PC must stay awake and Agent Monitor must remain open.

---

## 4. Command Contract & Limits

| Command | Access | Purpose |
|---|---|---|
| `/projects` | View | List open tracked projects and active agent counts |
| `/use <number or name>` | View | Select a permitted project for this principal |
| `/agents` | View | List non-archived agents in the selected project |
| `/agent <name>` | View | Show agent state, current card, tool, context %, tokens, estimated cost |
| `/board` | View | Show card counts and `doing` / `blocked` rows |
| `/limits` | View | Show provider usage windows, reset times, and `stale` status |
| `/usage` | View | Show `AgentView.tokens` per non-archived agent |
| `/queue <agent>` | View | List queued/open items with opaque IDs and age (no bodies) |
| `/send <agent> <text>` | Operator | Queue an idle-only prompt (4,000 UTF-8 byte max) |
| `/ask <text>` | Operator | Queue an idle-only prompt to `lead` |
| `/summary` | Operator | Queue fixed 6-line progress/blocker/next-step summary to `lead` |
| `/cancel <item>` | Operator | Cancel your own queued (not delivering) item |
| `/help` | View | List permitted commands |

- **Rate & replay limits:** 30 commands per 60 seconds per principal; age `> 300 s` or future skew `> 60 s` rejected; 48-hour deduplication (fail-closed at 100,000 entries).
- **Paging & screening:** Replies split at 1,800 UTF-16 units with `(page/total)` headers. Outbound text screens secrets, credentials, paths, and URLs; US-6 agent answers containing `/`, `%`, `=`, `$`, `` ` ``, or `word.ext` substrings are replaced with `[withheld for privacy]`. Attachments are never uploaded; only safe basenames are listed.

---

## 5. Failure Recovery

- **Network loss:** Transitions to `Error` with `retry_at` and reconnects using exponential backoff (`1, 2, 4, 8, 16, 32, 60 s` cap + jitter), respecting `Retry-After`.
- **Auth, scope, or conflict errors:** Stops retries until credentials, scopes, or competing webhooks/pollers are fixed.
- **Corrupt or tampered `connections.json`:** Fails closed with `Invalid bot storage`. Close Agent Monitor, remove or restore `%APPDATA%\AgentMonitor\bots\connections.json`, and reconfigure credentials if needed.

---

## 6. User-Only Live Verification Checklist

Run manually with real disposable bot accounts after offline validation:

1. **Setup timing:** Follow the Connections guide from credential entry to `/help` in `≤ 10 min` per platform.
2. **Latency:** Verify status commands and `/send` queue insertion complete in `≤ 5 s` on a normal connection.
3. **Identity & roles:** Discover User ID from rejection, test **View** vs **Operator** restrictions, confirm group/channel/MPIM refusal, and test two open tabs with two concurrent senders.
4. **Commands & US-6 replies:** Verify `/usage`, `/summary`, delivery proof notice, and correlated `in_reply_to` answer routing.
5. **Lifecycle & recovery:** Test PC sleep/reconnect, grant revocation mid-flight, **Disable all** + restart, **Remove** (including dual Slack token deletion), and competing-poller/webhook conflict handling.
6. **Platform specifics:**
   - **Telegram:** Native self-contact phone verification and offline backlog handling (>300 s rejected vs fresh accepted).
   - **Discord:** Global `BOT_DM` slash command visibility and late DM delivery after deferral.
   - **Slack:** Workspace install/reinstall, `/am` command collision fallback, and Socket Mode reconnect freshness (L4).

---

## 7. Third-Party Licences

All dependencies added for M28 in `crates/am-engine/Cargo.toml` are MIT-compatible (`MIT`, `MIT OR Apache-2.0`, `Apache-2.0`, `Apache-2.0 OR BSL-1.0`, `Apache-2.0 OR ISC OR MIT`, `MIT OR Apache-2.0 OR Zlib`, `CDLA-Permissive-2.0`). Retain third-party licence notices when distributing a notice bundle.
