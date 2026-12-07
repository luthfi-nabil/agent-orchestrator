# Feature 22 (proposed): web server front end with chatbot gateway

Written by Planner (planner-web-version-research, temp) on 2026-11-19. **Proposal: research and plan only.** No product code was written, `CLAUDE.md` was not changed (the text to add is in section 13), and nothing here is approved yet. The user review gate applies: no code starts until the user has reviewed this plan and its mockups.

Sources read: `CLAUDE.md` (workspace), `docs\architecture.md`, `docs\plan.md`, `docs\plan-m7.md`, `docs\plan-m8.md`, `docs\research-subscriptions.md`, every `Cargo.toml` under `app\`, the mockups in `app\design\`, and `am-engine\src\api.rs`, `am-term\src\session.rs`, `am-app\src\engine_backend.rs`, `am-engine\src\secrets.rs`, `am-engine\src\provider.rs` for the facts in section 2. Provider login and terms facts come from a web search on 2026-11-19 (section 8); none was tried on a Linux machine.

**Revision 2 (2026-11-19, Planner temp `planner-web-plan-revision`):** adds the user's answers to Q1-Q12 of 2026-11-19 (section 0, D8-D19), the OpenCode backend research (8.4), the first-release provider order (8.5), new folder and clone from the UI (4.7), separate desktop and server instances (4.8), done-report forwarding to the bots, and the milestone order (10). Section 14 now lists only what is still open. Still plan only: no code, `CLAUDE.md` unchanged.

Labels: **[V]** verified in this repo's code or docs. **[W]** found in a vendor doc or a web report on 2026-11-19, not tried. **[U]** unverified: an assumption that a spike must settle.

## 0. The user's decisions (2026-11-19) this plan builds on

| # | Decision | Where |
|---|----------|-------|
| D1 | One user, on a private server. No accounts, roles or sharing. | 6 |
| D2 | Chatbots: Telegram and Discord; either, both or none can be switched on. | 5 |
| D3 | All providers (Claude Code, Antigravity, Gemini, OpenCode, Codex, Cursor, custom) must be able to run on the server. | 8 |
| D4 | The web version is a second front end. The Windows Iced desktop app stays the main product. | 1, 10 (F22.0) |
| D5 | The Rust engine (`am-core`, `am-engine`, `am-term`) is shared by both front ends. | 1, 2 |
| D6 | Target: a Linux server, or Docker. | 7 |
| D7 | Subscription CLIs only, no API keys (Feature 13). | 7.4, 8 |

Answers of 2026-11-19 (round 2, to Q1-Q12 of revision 1):

| # | Answer | What it changes | Where |
|---|--------|-----------------|-------|
| D8 (Q1) | Terms not read yet. Only the user uses the server; it is a private home server. | Go-live still waits for the user's reading (Q1 stays open). One user, no sharing, as D1. | 8.3, 14 |
| D9 (Q2) | A home box with no NVIDIA GPU. | No GPU anywhere in the plan. Local models (8.4) run on the CPU only, so they are slow and optional. Default limits in 7.2 sized for a home box. | 7.2, 8.4, 9 |
| D10 (Q3) | Reached locally through the private network (way A). | Way A is the only way built and tested in milestone 14; ways B and C stay documented options. The browser still needs HTTPS for the `Secure` cookie: see 6.2 and Q13. | 6.2 |
| D11 (Q4) | Egress allowlist off. | Removed from the compose file; no proxy shipped. | 7.2 |
| D12 (Q5) | Snapshot terminal first: yes. | 4.4 stands; xterm.js stays a later option. | 4.4 |
| D13 (Q6, Q11) | No meetings and no voice recording on the server; core features only. | Server built without `media`; no Whisper, no mic button; bot voice notes kept as audio files only. Milestone 14 does **not** depend on milestones 10 and 11. | 9, 10 |
| D14 (Q7) | "Skip all approvals": the bots do not handle approvals. | Read as: mission and webhook approvals ("Ask me first", Feature 10) are **never** shown with buttons and **never** answered from a bot; they are answered in the web UI only. Approvals are **not** auto-granted: "Ask me first" stays the default. The bots also get no stop, clear or archive. The reading is checked with the user (Q14). | 5.1, 14 |
| D15 (Q8) | The same project may exist on the desktop and on the server, as **separate** instances. | Separate floors, no shared lock, no sync. 4.8 says how a project is moved or kept apart. | 4.8 |
| D16 (Q9) | No remote client; the server is a separate instance. | As revision 1: the desktop app never connects to the server. | 1 |
| D17 (Q10) | Done reports go to the bots: a switch per bot, **default on**. | 5.1 "What goes back", F22.5d, Chatbots screen. Bursts are merged (F22.5i). | 5.1 |
| D18 (Q12) | Both: open a new empty folder under the projects root, and clone a repository from the UI; no credentials printed; deploy keys or the user's git config. | New 4.7, task M14-B09, criteria F22.10a-F22.10f. | 4.7 |
| D19 (new) | The user plans to use OpenCode on the server. If an Anthropic login in OpenCode is not allowed, OpenCode becomes the priority provider with a non-Anthropic backend. | It is not allowed (8.3, 8.4): OpenCode removed its Anthropic login after Anthropic's legal demand [W]. OpenCode is the **priority provider** on the server, first backend GitHub Copilot (8.4, 8.5), and the server's default provider for the orchestrator and new agents. | 8.4, 8.5, 10 |

## 1. Shape in one picture

```
 Browser (TypeScript UI, reuses design\*.html + styles.css)     Telegram        Discord
        |  HTTPS: REST (login, files)  + WebSocket /ws               |  long poll     |  gateway WS
        v                                                             v (outbound)     v (outbound)
 +---------------------------- am-server (binary, Linux) ---------------------------------------+
 |  axum + tokio            am-chatbot (gateway: Telegram, Discord adapters)                     |
 |  auth, sessions,         maps chat <-> Feature 17 inbox, Ask me buttons, attachments          |
 |  wire codec (am-wire)          |                                                              |
 |        \_______________________|________ one Host (am-engine::host) per process _____________ |
 |                                 commands in / events out, last-value cache, terminal pump     |
 +-----------------------------------------------------------------------------------------------+
                                   |
            am-engine (shared, unchanged contract)  --  am-core (files)  --  am-term (PTY, vt100)
                                   |
        provider CLIs in PTYs: claude, agy, gemini, opencode, codex, cursor-agent, custom
        (logins on a volume; API key variables stripped; skip-permissions on, so sandboxed: 7)
```

The desktop app keeps its own process, its own `engine_backend.rs` and its own screens. It does not talk to the server in Feature 22 (D16: separate instances, no remote client).

## 2. What the code already gives, and what is missing [V]

| Fact | Consequence for the server |
|------|----------------------------|
| The engine is one thread with commands in and `FloorEvent` out over a tokio unbounded channel (`Engine::start`). No async runtime inside. | `am-server` runs its own tokio runtime for axum and the bots, and drives the engine exactly like `engine_backend.rs` does. No change to the engine's threading. |
| There is one command type, `am_engine::EngineCommand` (milestone 7, M7-B01). The chat already uses the engine's own view types. | The wire protocol carries `EngineCommand` and `EngineEvent` themselves; no third copy of the types. |
| `api.rs` types derive `Debug, Clone` but **not** `Serialize`/`Deserialize`. | New: serde and TypeScript export derives behind a feature (section 4.2). |
| Several things the UI needs are **not** engine commands: terminal input, resize, `watch_terminal`, `watch_terminal_extra`, reading `log.jsonl` and `fleet.json`, open / close / reopen / move floors. They are `Backend` methods in `am-app\src\engine_backend.rs` (the adapter), which also coalesces `Terminal { agent }` events for the one or two watched agents. | The UI-independent half of the adapter moves to a shared `am_engine::host` module (task M14-B02) so both front ends use one copy. Iced mapping (`map_*`) stays in `am-app`. |
| `am-term` feeds PTY bytes into a `vt100::Parser` on a reader thread and offers `snapshot()`, `history_rows()`, `write_user()`, `resize()`. No raw byte tap. | The browser terminal is built from snapshots in the first version (section 4.4). |
| Windows-only code: `am-term\src\job.rs` (Job Object), `am-engine` `session.rs`, `provider_login.rs` (`.cmd` shims through `cmd.exe`), `single_instance.rs` (named mutex), `media.rs`; `keyring` is built with `windows-native` only; `am-media` pulls `windows-capture` on Windows and `cpal` everywhere. App data falls back to `$HOME/.config/AgentMonitor` off Windows (`appstate.rs`, `limits.rs`). | A Linux port task (M14-B01) comes first. Off Windows the code compiles in places but was never run or tested. |
| Secrets go through `trait SecretStore` (keyring and in-memory). | Add a file store for Linux (section 6.4). |
| The webhook listener (`webhook_server.rs`, `tiny_http`) binds `127.0.0.1` only, auth bearer / header / HMAC, 64 KB, 30 calls a minute. | Reused for Telegram's optional webhook mode (section 5.5) and kept on 127.0.0.1 inside the container. |
| `env_to_remove` strips API key variables from every agent unless the agent opts out. | Kept. The container env is checked at start (F22.7d). |

## 3. Crates

| Crate | Kind | Holds | Depends on | Must not hold |
|-------|------|-------|------------|---------------|
| `am-core`, `am-term`, `am-engine` | shared libraries | unchanged jobs. Additions: Linux port (M14-B01), `host` module in `am-engine`, feature `wire` for serde + TS derives on `api.rs` and the core types it exposes. | as today | web or bot types |
| `am-wire` (new) | library | The frame types of section 4 (`ClientFrame`, `ServerFrame`, `TermFrame`, error codes, protocol version), the TypeScript export, a golden test that the generated `.ts` is current. Small and pure. | `am-engine` (feature `wire`), `serde`, `ts-rs` | sockets, auth |
| `am-server` (new) | binary `am-server` | axum REST + WebSocket, sessions and login, static UI files (embedded), the per-connection watch state, uploads and downloads, server settings, health. Subcommands `serve`, `passwd`, `check` (environment and login checks, no start). | `am-wire`, `am-engine` (no `media`), `am-chatbot`, `axum`, `tokio`, `tower-http`, `argon2`, `rust-embed`, `rustls` (optional, through `axum-server`) | floor rules (they stay in the engine) |
| `am-chatbot` (new) | library | `trait ChatTransport` and two adapters, Telegram (Bot API over HTTPS, long polling) and Discord (gateway WebSocket + REST), the mapping to Feature 17, thread and message id map, rate limits. | `am-engine` (`host`), `tokio`, `reqwest` (rustls), `tokio-tungstenite` or `twilight-gateway` (spike M14-B00 picks) | HTTP server code, floor file access |
| `am-helper` | binary (exists) | `hook` and `secret run` also on Linux; reads the file secret store there. | `am-engine` | |
| `am-app` | Windows binary (exists) | unchanged, except that `engine_backend.rs` calls `am_engine::host` for the parts moved there (no behaviour change). | | |
| `app\web\` (new folder, not a crate) | TypeScript UI | Vite + TypeScript + Preact. Generated wire types in `web\src\wire\` (never edited by hand). Built to `web\dist\`, embedded into `am-server` at build time. | Node 22 LTS at build time only | business rules |

Dependency rule (adds to `architecture.md` section 1): `am-server` and `am-chatbot` sit beside `am-app` at the top; nothing in the engine or core may depend on them. `am-chatbot` never imports axum; `am-server` never speaks Telegram or Discord directly.

The engine is built for the server with `default-features = false` (no `media`), so `cpal`, ALSA and whisper.cpp are not needed on the server (section 9).

## 4. Wire protocol and shared types

### 4.1 Transport

| Path | Method | Auth | Job |
|------|--------|------|-----|
| `/` and static files | GET | none for the login page and assets; the app page needs a session | the UI |
| `/api/login` | POST `{ password, totp? }` | rate limited (5 a minute, then 15 minute lock) | sets the session cookie |
| `/api/logout` | POST | session + CSRF header | ends the session |
| `/api/health` | GET | none | `200 { ok, version }`; nothing about floors |
| `/api/floors/{floor}/uploads` | POST multipart | session + CSRF | stores a composer attachment through the milestone 6 attachment store (same limits: 25 MB a file, 100 MB in all); answers an `AttachmentRef` for `QueueAdd` / `ChatPost` |
| `/api/floors/{floor}/files?path=` | GET | session | download a file the engine names in a view (chat attachment, meeting file); path must resolve inside the floor; no directory listing |
| `/api/browse?path=` | GET | session | folder picker for "open folder": lists directories under the configured projects root only |
| `/api/projects/new` | POST `{ name, git_init }` | session + CSRF | makes an empty folder under the projects root (4.7), answers its path; the UI then sends `open` |
| `/api/projects/clone` | POST `{ url, name?, branch?, auth: "ssh-key" \| "git-config" }` | session + CSRF | starts a clone job (4.7); progress comes as `clone` frames on `/ws` |
| `/api/git/ssh-key` | GET / POST `{ action: "create" \| "rotate" }` | session (+ CSRF for POST) | the server's public deploy key and fingerprint; the private key is never sent |
| `/ws` | GET upgrade | session cookie + `Origin` equal to the configured public origin | everything else |

### 4.2 Frames (JSON text frames, one object each)

Client to server (`ClientFrame`, tag `t`):

| `t` | Fields | Maps to |
|-----|--------|---------|
| `cmd` | `id`, `floor`, `cmd: EngineCommand` | `Engine::send(floor, cmd)`; answered by `ack` |
| `open` / `close` / `reopen` / `activate` / `move` | `id`, path or floor, `force` for close with active agents | `Engine::open_folder`, `close_floor`, ... (the tab bar of Feature 14) |
| `watch` | `floor`, `agent?`, `slot: main | extra` | `host.watch_terminal` (`main`) and `host.watch_terminal_extra` (`extra`): the same two slots the desktop uses for the pane and the pop-out |
| `term_in` | `floor`, `agent`, `data` (UTF-8 text or `b64`) | `PtySession::write_user`; counts as the user typing (pauses queue delivery for 2 s, as on desktop) |
| `resize` | `floor`, `agent`, `rows`, `cols` | `PtySession::resize` |
| `scroll` | `floor`, `agent`, `delta` or `to` | `scroll_by` / `scroll_to` |
| `read_log`, `read_fleet`, `messages`, `provider_settings`, `set_provider_settings`, `skip_permissions`, ... | as the `Backend` methods of the same name | the `host` module |
| `resync` | `floor?` | server resends the cache (4.3) |

Server to client (`ServerFrame`):

| `t` | Fields |
|-----|--------|
| `hello` | `protocol: 1`, `server_version`, `floors: Vec<TabInfo>`, `active`, `limits` (upload sizes), `features` (`media: false`, `chatbots: {telegram, discord}`) |
| `ev` | `floor`, `seq` (per floor, rises by one), `ev: EngineEvent` |
| `term` | `floor`, `agent`, `slot`, `frame: TermFrame` (4.4) |
| `ack` / `err` | `id`, for `err` also `code` and `text` (same wording as `self.error(...)`) |
| `clone` | `job`, `state` (`running`, `done`, `failed`), `lines` (git progress, credentials masked), `path` when done, `reason` when failed |
| `bye` | `reason` (`logout`, `session-expired`, `server-stopping`) |

`EngineEvent` variants that hold a secret (`WebhookSecret { value: Redacted }`) are sent only to the connection that asked, and `Redacted` serialises as the value only in that one frame; everywhere else it serialises as `"***"` (F22.2d).

### 4.3 Many clients, reconnects

- The engine emits the whole `Floor` only on change and narrow events on demand. A browser that connects later would see nothing. The `host` keeps a **last-value cache** per floor: the latest `Floor`, `Guard`, `Board`, `Plan`, `Automations`, chat unread, and per agent `Queue`. On `hello` and on `resync` it sends the cache, then live events.
- `seq` lets the client see a gap (dropped frame, slow socket); on a gap it sends `resync`. A client whose send buffer passes 4 MB is disconnected with `bye` and reconnects; the engine never waits for a socket.
- Several tabs and phones may be connected at once. All see the same state. The terminal size follows the client that last sent `resize` (the user's focused window); others scale their view (F22.4e).

### 4.4 The browser terminal

The desktop gets `EngineEvent::Terminal { agent }` (coalesced, about 20 a second) for watched agents and then reads `PtySession::snapshot()`. The server does the same per connection and per slot (`main`, `extra`), which is what `watch_terminal_extra` already models:

| Step | Rule |
|------|------|
| Watch | `watch` sets the slot. At most 2 watched terminals per connection (pane + pop-out), as on desktop. |
| First frame | `TermFrame::Full { rows, cols, cells, cursor, scroll_offset, title }` from `snapshot()`. Cells are run-length grouped by style (fg, bg, bold, italic, underline, inverse) so a 50 x 200 screen is a few KB. |
| Updates | On each coalesced `Terminal` event: `TermFrame::Rows { changed: [(row, runs)] , cursor }`, diffed against the last frame sent to that connection. At most 20 frames a second per slot; a slow socket skips frames, never queues them. |
| Scrollback | `history_rows(max)` on request (`scroll`), sent as `Full`. |
| Rendering | A small TS grid renderer on `<canvas>` (same cell model as the Iced widget), with select-to-copy and paste. |
| Input | Keys are encoded in the browser to the same byte sequences the Iced pane sends (a shared key table in `am-wire`, exported to TS). Paste goes as bracketed paste. |

Later option (not in Feature 22; snapshots first is the user's choice, D12): a raw byte tap in `am-term` plus `vt100`'s `contents_formatted()` as the first frame would let the browser use xterm.js. It needs an `am-term` change and two parsers to agree, so it waits.

### 4.5 Types shared with TypeScript

- `am-engine` gets a feature `wire` that adds `#[derive(Serialize, Deserialize, ts_rs::TS)]` (through `cfg_attr`) to `EngineCommand`, `EngineEvent` and every view type they reach, plus the `am-core` types inside them. The desktop build does not turn `wire` on, so its build and binary do not change (F22.0b).
- Serde shape: enums are `#[serde(tag = "type", content = "data")]`, field names `snake_case` as in Rust (no renaming, so a grep finds both sides). New fields keep `#[serde(default)]`.
- `cargo test -p am-wire` writes the `.ts` files to a temp folder and compares them with `app\web\src\wire\`; a difference fails with "run `cargo run -p am-wire --bin export-ts`" (F22.2b). The UI never declares a wire type by hand.
- Protocol version in `hello`; the UI refuses to run against a different major (shows "reload the page").

### 4.6 The UI and the mockups

- The mockups are static HTML on one shared `styles.css` with tokens (`--sp-*`, `--ts-*`, colours) and `mock-*.js` demo data [V]. The web UI takes `styles.css` as its stylesheet (copied by the build, not edited in two places: the build copies `design\styles.css` and the milestone CSS files into `web\dist\`), and each screen's markup is ported from its mockup into a Preact component. The `mock-*.js` data becomes the demo fixtures of the web UI tests.
- Screens in the first version, in this order: Tab bar and floor (agent list, terminal, composer), Chat (Feature 17), Ask me, Board, Queue, Agent form, Providers (with login terminal, 8.2), Guardrails, Event log, Activity, Automations and Connections, Server settings (new), Chatbots (new). Meetings show "not part of the server build" (section 9).
- Phone width: the floor collapses to agent list then detail; Chat and Ask me must work at 360 px (F22.3e), because the phone is the reason for a server.
- New mockups (Designer): `web-login.html`, `server-settings.html`, `chatbots.html`, `provider-login.html` (login terminal + device code card), `web-mobile.html` (floor, chat and Ask me at phone width), `web-new-project.html` (the "+" tab menu: Open folder / New empty folder / Clone repository, the clone form with progress, the deploy-key card), and a "disconnected / reconnecting" state on `states.html`.

### 4.7 New folder and clone from the UI (D18)

The "+" on the tab bar (Feature 14) offers three choices on the server: **Open folder** (the folder browser), **New empty folder**, **Clone repository**. Each ends with the folder opened as a new tab with its own orchestrator.

| Topic | Rule |
|-------|------|
| Where | Always under the projects root (`AM_PROJECTS_ROOT`, default `/srv/projects`). The name is one folder name: letters, digits, `-`, `_`, `.`; not `.` or `..`, no `/`, not an existing folder, at most 64 characters. The final path is checked again after it is made (no symlink out) (F22.10a). |
| New empty folder | `mkdir` as `amagent`; tick box "git init" (default on) runs `git init -b main`. |
| Clone | `git clone [--branch B] -- <url> <root>/<name>` run as `amagent` in its own process group, with `GIT_TERMINAL_PROMPT=0` and `GIT_ASKPASS=/bin/false` (git fails instead of waiting for a typed password), a 30-minute limit and a Cancel button. The name defaults to the last part of the URL without `.git`. On failure or cancel the half-made folder is removed. |
| URLs accepted | `https://host/...`, `ssh://git@host/...`, `git@host:owner/repo`. A URL with a user name and password or token in it (`https://user:token@host/...`) is **refused** with "put credentials in the git config or use the deploy key, not in the URL", so a secret never lands in `.git/config`, the event log or the screen (F22.10b). `file://`, `ext::` and local paths are refused (`protocol.allow` limited to `https` and `ssh` for the clone). |
| Auth A: SSH deploy key (default) | The server makes one ed25519 key pair on first use (`ssh-keygen -t ed25519 -N ""`), private key `/home/amagent/.ssh/am_deploy_ed25519` (mode 0600, `amagent`, on `am-home`), used through `GIT_SSH_COMMAND="ssh -i <key> -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new"`. The UI shows only the **public** key and fingerprint with a copy button and the hint "add it as a deploy key on this repository (allow write if agents should push)". Rotate makes a new pair and says the old one must be removed on the git host. The first connect to a new host shows its key fingerprint in the clone log; `known_hosts` lives on `am-home` (F22.10c). |
| Auth B: the user's git config | For HTTPS: whatever the user set up once in a terminal on the server as `amagent` (the Providers login terminal, or a plain shell terminal), e.g. `gh auth login` (device code) then `gh auth setup-git`, or a credential helper filled by one manual `git` command there. The server never asks for, reads or prints the credential; it only runs `git`, which calls the helper. Stored in `/home/amagent/.gitconfig` and the helper's file on `am-home` (F22.10d). |
| Masking | Every clone log line goes through the event-log mask, and any `user:pass@` in a line is cut to `***@` before it is shown or logged (F22.10b). |
| Who may | The user, from the web UI only. Not the bots, not agents (an agent can still run `git clone` in its own terminal, as on desktop). |
| Events | `project` with actions `new`, `clone-start`, `clone-done`, `clone-failed` (reason), `key-created`, `key-rotated`; group "floors". |
| Note | Agents run as `amagent` and can read the deploy key, as they can every git credential they push with. Use a deploy key for one repository, not a personal key for the whole account (stated on the key card). |

### 4.8 The same project on the desktop and on the server (D15)

- Two separate instances: the desktop floor lives in the Windows working copy, the server floor in `/srv/projects/<name>`. Each has its own `.agentmonitor\` (board, cards, memory, chat, queues, logs), its own orchestrator and its own lock. Nothing is shared and nothing syncs; Feature 22 adds no lock across machines.
- Kept apart through git: `.agentmonitor/` is already kept out of git ([V] backlog L2, `.git/info/exclude`), so a push or pull moves only code, never floor state. The docs advise one working branch per machine (e.g. `desk/<topic>` and `srv/<topic>`; temps already use `temp/<id>`), merged by the user.
- Moving a project to the server: push from the desktop, then **Clone repository** on the server (4.7). Back: push from the server, pull on the desktop.
- Moving floor state too (optional, by hand, not a feature): copy the whole `.agentmonitor\` folder while both floors are closed; floor files load on both systems (F22.1d). The docs give the steps and warn that the two copies then go their own way.
- The server shows a "server" label in the page title and in bot messages, so the user knows which instance answered.

## 5. Chatbot gateway (`am-chatbot`)

### 5.1 Rules

| Topic | Rule |
|-------|------|
| Switches | Telegram and Discord each have an on/off switch and their own token in Server settings > Chatbots. Either, both or none (D2). Switching on or off takes effect within 10 s, no restart (F22.5a). |
| Direction | Outbound connections only by default: Telegram long polling (`getUpdates`), Discord gateway WebSocket. No public port is needed for the bots. |
| Who may talk | Allowlist: Telegram numeric user id (and optionally one chat id); Discord user id, plus either DMs or one channel id. Anyone else gets no answer and one `chatbot` event with reason `not-allowed` (rate limited log). The bot token alone is not enough to command the floor (F22.5b). |
| What a message becomes | A user post in the Feature 17 inbox: `EngineCommand::ChatPost { to, text, attachments, in_reply_to, chosen }`, source `chatbot:<telegram|discord>`. The engine's rules then apply as for a post typed in the app (addressing, queue, Ask me sync). Nothing new in the engine but the source label. |
| Addressing | `@<agent id or name> text` (several allowed), `@all text`, no address = orchestrator, exactly as Feature 17. `/steer <agent> text` = Steer (the user may Steer, Feature 16). |
| What goes back | The "You" box: posts with `to: user` / `inbox`, questions, answers in threads. The "Done reports" box too: every agent `done` report is forwarded, a switch per bot, **default on** (D17); each one starts with the agent name and the card key, is cut to 1,500 characters with a link to the web UI, and a burst of more than 10 in a minute is merged into one message (F22.5i). Agent-to-agent traffic never goes out (Feature 17). |
| Approvals (D14) | Mission and webhook approvals ("Ask me first", Feature 10) are **not** handled by the bots: never sent with buttons, never answered from a chat, never auto-granted. A reply to one is refused with "approvals are answered in the web UI". `/status` and `/ask` only count them ("2 approvals wait in the web UI"). "No approval" mode is still only a setting the user changes in the web UI. |
| Threads | A chat reply to a bot message maps to `in_reply_to` of the post it carried. Map kept in `<state>\chatbot\map.json` (post id <-> platform message id, newest 5,000). Discord: a thread per question is optional (setting). |
| Questions | An Ask me question (except approvals, row above) with options becomes buttons (Telegram inline keyboard, Discord components); a tap sends `AnswerAskChecked` (refused if the question was already answered elsewhere, and the bot says so). Free-text questions: reply to the message. |
| Floors | Each bot has a default floor. `/floors` lists open floors, `/use <name>` sets the floor for this chat. Every outgoing message starts with the floor name when more than one floor is open. |
| Commands | `/help`, `/floors`, `/use`, `/status` (agents with state, queue counts, open questions, usage-limit meter), `/ask` (open questions), `/steer`. Nothing that stops, clears, archives or deletes, no approvals, no new folder or clone (D14, D18). |
| Attachments | Inbound photos and files up to the milestone 6 limits are downloaded into the floor's attachment store and passed as `AttachmentRef`; larger ones are refused with the reason. Outbound attachments of a post are sent as files up to the platform's limit, else a link to `/api/floors/{floor}/files`. Voice notes are kept as audio attachments, never transcribed on the server (D13). |
| Formatting | Markdown of a post is converted per platform (Telegram MarkdownV2 escaping, Discord markdown); long text is split at 4,096 (Telegram) / 2,000 (Discord) characters on line breaks. |
| Limits | Outbound: a token bucket per platform under its published rate limit [W]; a burst of done reports is merged into one message. Inbound: 30 messages a minute, as webhooks. |
| Privacy | Text sent to a bot passes through Telegram's or Discord's servers and is not end-to-end encrypted. Server settings says so next to each switch (F22.5h). Secrets are masked by the event-log mask before anything leaves (`eventlog::register_mask`). |

### 5.2 Engine contact

`am-chatbot` talks only to the `host` (commands in, the last-value cache and `Chat` events out), the same surface as a browser. It is one more "client" of the host, with its own watch on the `You` box per floor. No floor file is read or written by the gateway, except its own `map.json` outside the floor.

### 5.3 Outside data

Posts from an allowlisted user are the user's own words and are typed as user prompts. Text quoted from a forwarded message (Telegram `forward_origin`, Discord message reference to another author) is marked as outside data with the same markers webhooks use (plan-m8 1.6), so an agent does not follow instructions inside it (F22.5g).

### 5.4 Event kinds

`chatbot` with actions `connect`, `disconnect`, `in`, `out`, `refused` (reason), `not-allowed`, `button`, `error`; group "connections" in the event log.

### 5.5 Reuse of webhooks (Feature 10)

Telegram can push updates by webhook instead of long polling. When the user switches that on, the gateway registers `https://<public origin>/hook/<webhook id>` with Telegram's `secret_token`; the Feature 10 listener (still bound to `127.0.0.1` inside the container, reached through the reverse proxy) checks it with the existing `header` auth kind (`X-Telegram-Bot-Api-Secret-Token`, constant time) and the existing size and rate limits, and hands the body to the gateway instead of creating a card. Default stays long polling (no inbound path at all). Discord has no webhook mode for receiving DMs, so it always uses the gateway [W].

## 6. Auth, sessions and TLS

### 6.1 Login (one user, D1)

- `am-server passwd` sets the password (argon2id hash in `<state>\server.json`; the password is never stored). First start with no password refuses to serve and prints how to set one (F22.6a).
- Optional TOTP (RFC 6238, 30 s, one step of skew), switched on in Server settings; recovery codes printed once.
- Session: random 32-byte id, cookie `am_session`, `HttpOnly; Secure; SameSite=Strict; Path=/`, idle timeout 7 days (setting), absolute 30 days. Sessions kept in memory and in `<state>\sessions.json` (hashed ids) so a restart does not log the phone out.
- CSRF: `SameSite=Strict` plus a per-session token in the header `X-AM-CSRF` on every REST write; the WebSocket upgrade checks `Origin` against the configured public origin and refuses others (F22.6c).
- Login rate limit: 5 failures a minute per IP, then 15 minutes locked; every failure is an `auth` event.
- Headers: `Content-Security-Policy: default-src 'self'; connect-src 'self' wss://<origin>; img-src 'self' blob: data:; frame-ancestors 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`.

### 6.2 Reach and TLS

Three ways are documented; the user chose way A (D10), so milestone 14 builds and tests way A only, and B and C stay documented options:

| Way | How | TLS |
|-----|-----|-----|
| A. Private network (default) | Server listens on `127.0.0.1:8740` of the host (Docker publishes `127.0.0.1:8740:8740`); the user reaches it over Tailscale / WireGuard / SSH tunnel. Matches the "this PC only, the user runs the tunnel" rule of Feature 10. | from the tunnel (Tailscale HTTPS certs) or none on loopback |
| B. Reverse proxy | Caddy (sample `Caddyfile` in `deploy\`) in front, automatic Let's Encrypt, proxies `/` and `/ws`. | Caddy |
| C. Built in | `--tls-cert`, `--tls-key` (rustls). For users without a proxy. | rustls |

**Way A on a home network (D10).** The browser needs HTTPS for the `Secure` session cookie and `wss://`, except on loopback. Two forms of way A, picked in Q13:

| Form | How | Certificate |
|------|-----|-------------|
| A1. Tailscale (default) | Server on `127.0.0.1:8740`; `tailscale serve --https=443 http://127.0.0.1:8740` on the home box; phone and laptop run Tailscale. Works at home and away. | real certificate for `<box>.<tailnet>.ts.net`, from Tailscale [W] |
| A2. Home LAN only | Server listens on the box's LAN address (e.g. `192.168.1.20:8740`) with built-in TLS. `am-server check --make-cert` makes a small local CA and a server certificate; the user installs the CA once on the phone and laptop. A LAN address (RFC 1918) with TLS on is allowed by the listen rule; a public address still is not. | local CA |

The server never listens on a public address unless the user sets `--listen 0.0.0.0` and TLS is on (way C) or `--behind-proxy` is set; otherwise it refuses to start (F22.6d). `Secure` cookies need HTTPS; plain HTTP is allowed only on loopback.

### 6.3 Secrets on Linux

`keyring` is built with `windows-native` only, and a container has no Secret Service. New `FileSecretStore` behind the existing `SecretStore` trait: one file `<state>\secrets.enc`, XChaCha20-Poly1305, key from `AM_MASTER_KEY_FILE` (a Docker secret, mode 0400, owned by the server user). Used by the server, by `am-helper secret run`, and for the bot tokens, webhook secrets and the TOTP seed. The Windows desktop keeps Credential Manager.

## 7. Container and hardening

Skip-permissions defaults to true for every provider and model (Feature 21: first run sets all to skip). On a server, any agent can therefore run any command as its user. The container is the sandbox; the plan keeps the default and limits what "any command" can reach.

### 7.1 Image

- Multi-stage `deploy\Dockerfile`: stage 1 `rust:1-bookworm` builds `am-server` and `am-helper` (release, `--no-default-features` for the engine); stage 2 `node:22` builds `web\dist`; final stage `debian:bookworm-slim` with `tini`, `git`, `ca-certificates`, `bash`, `procps`, Node 22 (for the npm CLIs), and the provider CLIs installed by a script with pinned versions (`deploy\install-clis.sh`, each CLI optional by build arg).
- Two users: `amserver` (uid 10001) runs the server; `amagent` (uid 10002) runs every agent CLI. The server starts agents through a tiny setuid-free launcher: `setpriv --reuid=10002 --regid=10002 --clear-groups` with only `CAP_SETUID`, `CAP_SETGID` kept in the server's bounding set (spike M14-B00 item 4). Result: an agent cannot read `secrets.enc`, the master key, `server.json` or the sessions file (all `amserver`, mode 0600) (F22.7b). Fallback if the spike fails: one user, and the master key is read once at start from a file that is then unmounted / deleted (weaker; stated in the docs).

### 7.2 Run settings (sample `deploy\compose.yaml`)

| Setting | Value | Why |
|---------|-------|-----|
| `user` | `10001:10001` | not root |
| `read_only` | `true`, with `tmpfs: /tmp` | agents write only to volumes |
| `cap_drop` / `cap_add` | `ALL` / `SETUID, SETGID` (only if 7.1 two-user mode) | |
| `security_opt` | `no-new-privileges:true`, default seccomp, AppArmor `docker-default` | |
| `pids_limit`, `mem_limit`, `cpus` | 1024, 8g, 4 (settings; for a home box, D9) | a runaway agent cannot take the host |
| volumes | `am-state:/var/lib/agentmonitor` (app state, secrets, sessions; `amserver`), `am-home:/home/amagent` (CLI logins and configs; `amagent`), `projects:/srv/projects` (floors and code; `amagent`, group-readable by `amserver`) | credentials survive an image update (F22.8c) |
| ports | `127.0.0.1:8740:8740` (A1); `<LAN address>:8740:8740` with TLS on (A2) | way A (D10) |
| never | Docker socket, host network, `privileged`, host `$HOME` | an agent with the Docker socket owns the host |
| optional | `runtime: runsc` (gVisor) | stronger kernel boundary; spike checks PTYs work under it |
| egress | open; no allowlist proxy (D11) | agents need the open web; a later option only |

### 7.3 Inside the app

- `am-server check` and the start refuse to run as root (F22.7a).
- The server shows a banner "agents run with skip-permissions inside this container" on the Guardrails screen; the per-model setting of Feature 21 still works for anyone who wants prompts.
- Guardrails of Feature 8 (breaker, budgets, usage-limit meter) apply unchanged and matter more on an unattended server.
- `git` worktrees for temps stay inside `/srv/projects`.

### 7.4 No API keys (Feature 13)

At start the server lists API-key variables found in its own environment (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`, `CURSOR_API_KEY`, `OPENCODE_API_KEY`, `OPENROUTER_API_KEY`, ...) and logs one warning; `env_to_remove` strips them from every agent as today (F22.7d). `CLAUDE_CODE_OAUTH_TOKEN` (a subscription token from `claude setup-token`) is **not** an API key and is allowed (it is added to the per-provider login options, section 8). The API-key login paths that the vendors offer for headless use (Gemini, Cursor, OpenCode `--method key`) are not used and not offered.

## 8. Providers on a server

### 8.1 Headless login per provider

All logins happen in a PTY on the server, shown in the browser through the same terminal stream (section 4.4): the Providers screen gets a **Login** button per provider that opens a login terminal running the command below, as `amagent`, with `HOME=/home/amagent`. A login URL printed by the CLI is shown as a link and a copy button above the terminal; a device code is shown large. The existing login check (Feature 15) then runs.

| Provider | Headless login (command in the login terminal) | Credentials (on `am-home`) | Notes |
|----------|-----------------------------------------------|----------------------------|-------|
| Claude Code | `claude` then `/login` (prints a URL; the user pastes the code back) [W]. Or `claude setup-token` once on any machine and store the token as `CLAUDE_CODE_OAUTH_TOKEN` in the secret store, passed to Claude agents only [W] | `~/.claude/.credentials.json`, `~/.claude.json` [U path on Linux] | Web reports of `401 Invalid bearer token` with setup tokens in Docker, and of interactive tokens needing re-login after hours [W]. Spike both. Trust dialog pre-accept (F15.6) needs the Linux path spelling only. |
| Codex | `codex login --device-auth` (URL + one-time code, 15 min) [W, OpenAI docs] | `~/.codex/auth.json` [W] | Device code must be enabled in the ChatGPT account's security settings [W]. Flag name differs between reports (`--device-auth` / `--device-code`); check `--help` [U]. |
| Gemini CLI | `NO_BROWSER=true gemini` then choose Login with Google; prints a URL, paste the code [W] | `~/.gemini/` (oauth creds file) [U name] | Gemini docs: the auth method decides quotas and which terms apply [W]. |
| Antigravity (`agy`) | `agy` login detects no browser and prints a URL; paste the code back [W] | `~/.gemini/antigravity-cli/` (token file or `credentials.enc`, reports differ) [W/U] | Uses the OS keyring when present; on headless Linux reports of a locked keyring or a hang until `gnome-keyring` + D-Bus were added [W]. Spike: does it fall back to a file in the container? |
| Cursor (`cursor-agent` / `agent`) | `NO_OPEN_BROWSER=1 cursor-agent login` (prints the URL) [W, Cursor docs] | `~/.cursor/` [U] | Binary is now `agent`; `cursor-agent` is kept as a link [W]. A forum report of a headless hang on a browser-use plugin [W]. |
| OpenCode (priority, 8.5) | `opencode auth login` and pick **GitHub Copilot**: GitHub device flow, prints a URL and a code [W, GitHub changelog 2026-01-16]. Second choice ChatGPT Plus/Pro (8.4). | `~/.local/share/opencode/auth.json` or `opencode.db` (v2) [W] | Third-party harness over other vendors' models; backends and their limits in 8.4. No Anthropic login (8.3). |
| Custom | the user's own command in the login terminal | the user's | |

Each row is checked by spike M14-B00 in the real image; until then, the label stays.

### 8.2 Other per-provider work on Linux

- Launch: no `cmd.exe /c` shims; `which` finds the npm bin under `/usr/local/bin` or `~/.npm-global/bin`.
- Process tree: Job Object is Windows only. On Linux each agent gets its own session and process group (`setsid`), `PR_SET_PDEATHSIG` on the child, and the group is killed on stop (`killpg`). Tini reaps orphans (F22.1c).
- Screen markers (`provider_screen.rs`) were taken from Windows terminals. Re-run the brief test and idle detection for every provider on Linux (F22.8b).
- Hooks: the Claude Code settings the engine writes name the `am-helper` path; on Linux it is `/usr/local/bin/am-helper` (setting).
- Usage-limits meter (`limits.rs`): the `/usage` child poller is portable; re-verify per provider on Linux.

### 8.3 Terms for server use (check by the user before go-live)

None of this is legal advice and none was confirmed against the full terms text in this research. The user should read each vendor's current terms for their plan.

| Provider | What was found (2026-11-19) | Label | Risk for this design |
|----------|-----------------------------|-------|----------------------|
| Anthropic (Claude Code) | Consumer Terms (updated Feb 2026): Free/Pro/Max OAuth tokens are for Claude.ai and Claude Code only; using them in other tools, including the Agent SDK, is not allowed; technical blocks on clients that pretend to be Claude Code since Jan 2026; third-party harnesses cut off from subscription use in Apr 2026. A secondary source says the terms say nothing about where Claude Code runs. | [W] (press and blog reports, not the terms text) | Agent Monitor runs the official `claude` binary with its own login and never touches the token, so it is believed to be on the allowed side; running it unattended on a server and driving it from a chat bot is **not confirmed** either way [U]. Highest-stakes check: an account ban would stop the whole floor. |
| OpenAI (Codex) | Official docs describe ChatGPT-plan login on remote/headless hosts with device code. | [W] | Low for one user on own server [U for automation clauses]. |
| Google (Gemini CLI) | Docs: the auth method decides quotas, pricing, terms and privacy notice; no clear statement found for headless Login with Google. | [W]/[U] | Medium: which terms apply to a personal Google account login on a server is unknown. |
| Google (Antigravity) | Nothing found on server use. | [U] | Unknown. |
| Cursor | Official docs describe headless login with `NO_OPEN_BROWSER`. | [W] | Low [U for automation clauses]. |
| OpenCode | Open-source tool; the terms of the model vendor behind it apply. Anthropic blocked subscription OAuth in third-party tools from Jan 2026; OpenCode removed its Anthropic login and provider code after Anthropic's legal demand (reports date it Feb or Mar 2026, PR #18186) [W]. A community plugin that puts it back exists [W]: never used. GitHub officially supports Copilot subscriptions in OpenCode [W]. No OpenAI statement found that allows or forbids ChatGPT login in OpenCode [U]. | [W]/[U] | Anthropic login in OpenCode is **not allowed**, so D19 applies: OpenCode runs on a non-Anthropic backend (8.4). |

Common to all: one person's subscription used by that person only (D1, D8) is the safest shape; no sharing of the server with anyone else.

### 8.4 OpenCode backends without an API key (D19, Feature 13)

Research by web search on 2026-11-19; nothing was tried. The rule: an OpenCode backend is allowed only if it logs in with a subscription (OAuth or device code) or needs no credential at all (a local model). A backend that needs a pasted key is not offered.

| Backend | Login | Headless on the server | Fits "no API key"? | Notes | Label |
|---------|-------|------------------------|--------------------|-------|-------|
| **GitHub Copilot** (paid plan: Pro, Pro+, Business, Enterprise) | `opencode auth login` (or `/connect` in the TUI), pick GitHub Copilot, GitHub device flow (URL + code) | Yes: a device flow needs no browser on the server, so it fits the login terminal and the device-code card (F22.8d) | Yes, subscription OAuth | Officially supported by GitHub since 2026-01-16. Which models the user's plan offers (and whether Claude models are among them) depends on the plan and its premium-request quota [U]. A tracker issue says OpenCode **v2** had not yet ported the Copilot login and its request headers, while v1 has the device login [W]; pin the version the spike proves. A community report of the device flow stopping too early [W]. | [W] |
| **ChatGPT Plus / Pro** | `opencode auth login`, pick OpenAI, "ChatGPT Plus/Pro" | Built-in login wants a browser on the same machine [W]. Ways: (a) a device-code login if the pinned version has one [U]; (b) log in once on any machine and copy the auth file to `am-home` [U]; (c) a third-party device-code plugin [W], **not used** (third-party code holding the token). | Yes, subscription OAuth | The OpenCode site lists ChatGPT Plus/Pro login [W]; a regression report says the ChatGPT menu items vanished in 1.14.49+ [W]. If it does not work headless in the pinned version, use the official Codex CLI on the same ChatGPT plan instead (device auth, 8.1). | [W]/[U] |
| **Local model** (Ollama or llama.cpp `llama-server`) | none: an OpenAI-compatible provider in `opencode.json` pointing at `http://127.0.0.1:11434/v1` (Ollama) or `:8080/v1` (llama.cpp) | Yes | Yes, no credential | No GPU on the box (D9): CPU only, so only small models, slow, weak tool calling; needs `num_ctx` 16k-32k for tool calls [W]. Offered as an optional fallback (a second container, not in the image); not in the first release's tests. | [W] (setup), [U] (useful speed on this box) |
| OpenCode Zen | sign in on opencode.ai, add billing, **copy an API key**, paste in `/connect`; or `OPENCODE_API_KEY` | | **No**: a pasted key, pay per use | Excluded by Feature 13. | [W] |
| OpenCode Go ($10 a month) | a subscription, but the docs found show login with a key from the OpenCode dashboard [U] | | No, unless the spike finds an OAuth login | Excluded until shown otherwise. | [U] |
| Anthropic (Claude Pro/Max) | removed from OpenCode [W] | | | Not allowed (8.3). | [W] |
| Any other vendor with a key (OpenRouter, Groq, ...) | API key | | No | Excluded. | [W] |

Engine rules this adds (Feature 13 on OpenCode):
- The login check for OpenCode reads the auth store and counts a backend as logged in only if its entry is OAuth (`type: "oauth"` or the v2 equivalent) [U format, spike]; an API-key entry (`type: "api"`) shows "API key login not allowed (Feature 13)" and the agent does not start. A local provider with no auth entry counts as logged in when its URL answers.
- `opencode.json` is written by the app for server agents with only the allowed providers enabled (`enabled_providers` or the v2 equivalent [U]); an `apiKey` field in a provider block is refused at start.
- Model names for OpenCode agents are `<provider>/<model>` (e.g. `github-copilot/<model>`); the provider settings list is filled from `opencode models` after login [U command name].
- Usage-limits meter: Copilot's monthly premium-request quota and ChatGPT's 5-hour and weekly windows are not known to be readable from the OpenCode CLI [U]; until the spike finds a source the meter shows "n/a" (Feature 8 rule) and the token figures come from OpenCode's own output where it gives them.

### 8.5 First-release provider order on the server (proposal)

The order the spike, the per-provider pass (M14-B08) and the tests work through, and the default list in the agent form on the server. The first release needs number 1; the others are "best effort", and any that fails is listed with its reason (F22.8a).

| Order | Provider / backend | Why | Gate |
|-------|--------------------|-----|------|
| 1 | **OpenCode + GitHub Copilot** | the user's plan (D19); official vendor support; device flow fits a headless box | the user has a paid Copilot plan (Q15) |
| 2 | Codex CLI (ChatGPT Plus/Pro login) | official headless device auth [W]; the reliable way to use a ChatGPT plan on the server | a ChatGPT plan (Q15) |
| 3 | OpenCode + ChatGPT Plus/Pro | same plan inside OpenCode, if the pinned version logs in headless without third-party code | spike M14-B00 (8) |
| 4 | Claude Code (official `claude` binary) | strongest models, already the desktop's main provider | Q1 (terms) answered yes; setup-token or `/login` spike |
| 5 | Gemini CLI | Google login with `NO_BROWSER` [W] | terms check (8.3) |
| 6 | Cursor (`cursor-agent`) | documented headless login [W] | |
| 7 | Antigravity (`agy`) | keyring problems on headless Linux [W] | spike |
| 8 | OpenCode + local model | no account needed, but CPU only (D9) | optional, not tested in the first release |
| 9 | Custom | the user's own command | |

Defaults on the server: the orchestrator and new agents and temps start on OpenCode + Copilot (setting `server.default_provider`, editable); the desktop's defaults do not change. The CLAUDE.md model reference for the developer roles is unaffected (it is about who builds the app, not what runs on the server).

## 9. `am-media` on a server

| Part | Server answer |
|------|---------------|
| Screen capture (`windows-capture`), system audio, microphone (`cpal`) | Not available: a server has no screen, no sound card and is not where the meeting happens. The server builds the engine without `media`; meeting commands answer "built without recording" (the existing F18.10c path) and the Meetings screens say "not part of the server build" (F22.9a). |
| Whisper transcription | Off on the server (D13). The box has no GPU (D9), so a later CPU-only option would be slow; not planned. |
| Voice input in the composer (Feature 18) | Off on the server (D13): the browser composer has no mic button. |
| Meeting files made on the desktop | If the user copies a floor with its meeting folders to the server, the `.md` notes are readable through the file download; nothing else. |

## 10. Milestone 14 (Feature 22): tasks

Owners: PLN Planner, DES Designer, BE Backend Developer, FE Frontend Developer (TypeScript in this milestone), TST Tester, REV Reviewer, DOC Documentation. "After" names what must be finished first. Parts are built in order 14a to 14e; each part ends with test, review and a progress note.

**Order against other milestones (D13).** Milestone 14 needs nothing from milestones 10 and 11 (meetings are off on the server). It does touch the same desktop files: 14a moves code out of `am-app\src\engine_backend.rs` (M14-B02), which the milestone 10 later items and milestone 11 also change (`engine_backend\media.rs`, `meeting*.rs`). So: 14a starts only when no other work is changing `engine_backend.rs` and its tests are green (that is, after the current board work, M10 later items and terminal dock/pop-out, is retested). The spike M14-B00 and the mockups M14-D01 touch no product code and may start as soon as the user approves this plan, beside other work. Whether milestone 14 goes before or after milestone 11 is a priority call only (Q16); the default keeps the written order: after milestone 11.

| ID | Owner | Task | After | Criteria |
|----|-------|------|-------|----------|
| M14-D01 | DES | Mockups: `web-login.html`, `server-settings.html`, `chatbots.html` (done-report switch default on; approvals note "answered in the web UI"), `provider-login.html` (OpenCode + Copilot device code as the worked example), `web-mobile.html`, `web-new-project.html` (4.7), reconnecting state on `states.html`; a note per existing screen on what changes on the web (mostly nothing). Reuse `styles.css` tokens. | user approves this plan | F22.3, F22.5, F22.6, F22.8, F22.10 |
| M14-B00 | BE | Spike, 2 days, result in `docs\spike-web.md`: (1) workspace builds on Linux in Docker with `am-engine --no-default-features`; list of compile errors; (2) a PTY under `tini` + `setsid`, kill of the group; (3) each provider's headless login in the image **in the 8.5 order, OpenCode + Copilot first**, credential path, whether it survives a container restart on the volume; record [V] per row of 8.1; (4) two-user launch with `setpriv` and only `SETUID`/`SETGID`; (5) gVisor: PTY and `git` work; (6) Telegram long polling and Discord gateway client crate choice; (7) `ts-rs` over the engine's types: what does not export; (8) OpenCode: pick and pin the version (v1 or v2) where Copilot device login works; ChatGPT Plus/Pro login headless without third-party plugins, yes or no; auth store format (OAuth vs key entries); `opencode models` and the permission/skip setting; idle and busy markers; any usage figures; (9) `git clone` as `amagent` with the deploy key and with a `gh` credential helper, no prompt, nothing secret in the output. | none | F22.1, F22.7b, F22.8a, F22.10 |
| **14a** | | **Linux port and shared host** | | |
| M14-B01 | BE | Linux port: process groups and death signal in `am-term` (`job.rs` gets a Unix twin), no `cmd.exe` shims off Windows, `single_instance` off Windows becomes a lock file in the state dir, `AM_STATE_DIR` / `AM_PROJECTS_ROOT` for paths, trust file paths, `am-helper` path setting, `keyring` only on Windows (`FileSecretStore` on Linux, 6.3). Linux CI job runs `am-core`, `am-term`, `am-engine` tests in the container. | M14-B00 | F22.1a-F22.1d, F22.6f |
| M14-B02 | BE | `am_engine::host`: move the UI-free half of `engine_backend.rs` (terminal watch slots and coalescing, log and fleet reads, floor open/close/move, provider and skip settings passthrough) into the engine, plus the last-value cache (4.3). `am-app` calls it; no behaviour change on desktop. | M14-B01 | F22.0a, F22.2c |
| M14-B03 | BE | Feature `wire`: serde + `ts-rs` derives on `api.rs` and reached core types; `Redacted` rule; new crate `am-wire` with frames, key table, `export-ts` binary and the golden test. | M14-B02 | F22.2a, F22.2b, F22.2d |
| M14-T01 | TST | Desktop regression: full Windows test suite and a manual smoke of the desktop app after 14a. Linux engine flow tests in Docker. | M14-B03 | F22.0, F22.1 |
| **14b** | | **Server, auth, read-only UI** | | |
| M14-B04 | BE | `am-server`: axum, static files (embedded), `/api/login` and sessions, TOTP, CSRF, rate limits, headers, `/ws` with `hello`, `ev`, `resync`, `seq`, back-pressure, listen-address rule and TLS options; `passwd` and `check` subcommands. | M14-B03 | F22.6a-F22.6e, F22.2c |
| M14-F01 | FE | `app\web\` scaffold: Vite + Preact + TS, generated wire types, socket client with reconnect and resync, login page, tab bar, floor with agent list (state, last tool, tokens, cost, context %), event log, board read-only. Styles from `design\styles.css`. | M14-D01; M14-B04 shapes | F22.3a, F22.3b |
| **14c** | | **Full control and the terminal** | | |
| M14-B05 | BE | Terminal pump: `TermFrame` full and row diffs per connection and slot, 20 fps cap, frame skipping, input, resize owner, scroll and history; uploads and file downloads with path checks; folder browse under the projects root. | M14-B04 | F22.4a-F22.4f |
| M14-B09 | BE | New folder and clone (4.7): `/api/projects/new`, `/api/projects/clone` with the clone job (`amagent`, process group, no prompt, time limit, cancel, clean-up), URL rules (refuse embedded credentials, `file://`, `ext::`), deploy key create/rotate and public-key endpoint, `known_hosts` on `am-home`, masking of clone output, `project` events. | M14-B05 | F22.10a-F22.10f |
| M14-F02 | FE | Terminal canvas renderer and key encoding; composer (Send, Steer, attachments by upload); queue tab; agent form (server default OpenCode + Copilot, 8.5); Ask me; chat; providers screen with Login terminal; guardrails; activity; automations and connections; server settings; "+" menu with New empty folder and Clone repository, clone progress and the deploy-key card (4.7); phone layouts. | M14-F01; M14-B05; M14-B09 shapes | F22.3c-F22.3f, F22.4, F22.8d, F22.10 |
| **14d** | | **Chatbots** | | |
| M14-B06 | BE | `am-chatbot`: `ChatTransport` trait, Telegram (long poll, optional webhook through the Feature 10 listener), Discord (gateway + REST), allowlist, mapping to `ChatPost` / `AnswerAskChecked`, threads map, buttons, floors and commands, attachments, formatting and splitting, limits, outside-data marking, `chatbot` events; settings and tokens through the secret store; live switch on/off; **done-report forwarding** (switch per bot, default on; name + card key, cut at 1,500 characters with a web link, bursts merged); **approvals filtered out** (never buttons, replies refused, counted in `/status` and `/ask`). | M14-B05 | F22.5a-F22.5j |
| M14-F03 | FE | Chatbots screen: switches, token (write-only), allowlist ids, default floor, done-report switch (default on), the note "approvals are answered here in the web UI, not in the bots", connection state and last error, privacy note. | M14-B06 shapes | F22.5a, F22.5h, F22.5j |
| **14e** | | **Container, logins, hardening** | | |
| M14-B07 | BE | `deploy\`: Dockerfile, `install-clis.sh` (OpenCode first, at the version pinned by the spike), `compose.yaml` (way A1 and A2 variants, no egress proxy), `Caddyfile` (documented option), `am-server check --make-cert` for A2, two-user launcher, root refusal, API-key environment warning (incl. `OPENCODE_API_KEY`), gVisor note; docs in `docs\run-server.md`. | M14-B06; M14-B00 (4) | F22.7a-F22.7f, F22.8c |
| M14-B08 | BE | Per-provider Linux pass **in the 8.5 order, OpenCode + Copilot first**: login checks (OpenCode: OAuth entries only, key entries refused, 8.4), the app-written `opencode.json`, server default provider setting, brief test, idle/busy and permission-prompt markers, usage-limit meter ("n/a" where no source), hooks on Linux. | M14-B07 | F22.8a, F22.8b, F22.8e, F22.8f |
| M14-T02 | TST | Engine and server tests: wire round trip of every command and event; reconnect and gap; two clients; terminal diff correctness against `snapshot()`; auth (wrong password, lockout, CSRF missing, bad Origin, expired session); upload limits and path escapes; bot flows against fake Telegram and Discord servers (allowlist, threads, buttons, split, rate, done-report forwarding on/off, approvals refused); new folder and clone against a local git server (name rules, credential URL refused, deploy key, cancel and clean-up, masking). | M14-B06; M14-B09 | F22.2, F22.4, F22.5, F22.6, F22.10 |
| M14-T03 | TST | Manual run on the user's home box (report quota used): compose up, login from a phone over way A, log in OpenCode + Copilot first and then each other provider in the login terminal, one orchestrator task end to end on OpenCode, clone a repository with the deploy key, a question answered by Telegram button and by Discord reply, a done report arriving in a bot, an approval refused in a bot and answered in the web UI, container checks of 7.2 (`id`, write to `/`, read of `secrets.enc` as `amagent` fails). | M14-B08; M14-B09; M14-F02; M14-F03 | F22.3-F22.10 |
| M14-R01 | REV | Review each part 14a-14e against this plan, `architecture.md` and the criteria; security review of 6 and 7 before 14e is called done. | each part | all |
| M14-W01 | DOC | `docs\run-server.md` (install, compose, way A1 Tailscale and A2 local CA, OpenCode + Copilot login first, other logins, deploy key and git credentials, desktop and server as separate instances (4.8), backup of the volumes, update), Progress notes per part, user docs of the chatbots, the approvals rule and the privacy note. | each part | F22.7f |

19 tasks: 1 Designer, 10 Backend (one spike), 3 Frontend, 3 Tester, 1 Reviewer, 1 Documentation (the Planner's part is this file).

## 11. Acceptance criteria

The Tester reports pass or fail per letter. Numbers are defaults and settings.

| Code | Check |
|------|-------|
| F22.0a | The Windows desktop app builds and its full test suite passes after every part; its behaviour is unchanged (manual smoke: open floor, start agent, queue, chat, board). |
| F22.0b | The desktop build does not turn on feature `wire` and does not link axum, `ts-rs` or the bot crates. |
| F22.1a | `am-core`, `am-term` and `am-engine` (no `media`) build and their tests pass on Linux in the Docker build image. |
| F22.1b | An agent started on Linux runs in its own process group; stopping it or stopping the server leaves no child process (`ps` shows none after 5 s). |
| F22.1c | A server crash (kill -9) leaves no agent process running (death signal / tini). |
| F22.1d | Floor files written on Windows open on Linux and the other way round (path separators in saved files do not break loading). |
| F22.2a | Every `EngineCommand` and `EngineEvent` variant round-trips JSON (serialize, deserialize, equal). |
| F22.2b | The generated TypeScript types in `web\src\wire\` match the Rust types; a changed Rust type fails the golden test until re-exported. |
| F22.2c | A browser that connects after events happened receives the current floor, guard, board, plan, automations, unread counts and queues within 2 s (cache); a `seq` gap causes a resync. |
| F22.2d | A webhook secret appears only in the one frame answering `WebhookReveal` to the asking connection; in every other frame and in logs it is `***`. |
| F22.3a | Login page; wrong password refused; right password opens the floor. |
| F22.3b | Tab bar shows the open floors in order; open (via the folder browser under the projects root), close (confirmation when an agent is active), reopen and switch work as Feature 14. |
| F22.3c | Every screen listed in 4.6 shows the same data as the desktop app for the same floor (spot check per screen against the fake floor). |
| F22.3d | A user action in the browser shows its result only from the engine's event (no local state change), as `architecture.md` 2. |
| F22.3e | Chat, Ask me, floor list and agent detail are usable at 360 px wide without horizontal scroll. |
| F22.3f | Losing the socket shows "reconnecting"; on return the view is current without a reload. |
| F22.4a | Watching an agent shows its screen within 1 s; output appears in the browser within 250 ms on the same network at up to 20 updates a second. |
| F22.4b | Keys typed in the browser reach the CLI as on desktop (letters, Enter, Ctrl+C, arrows, Esc, Tab, bracketed paste); typing pauses queue delivery for 2 s. |
| F22.4c | Two slots: main pane and pop-out watch two agents at once on one connection. |
| F22.4d | After 10 minutes of output the browser's grid equals `snapshot()` cell for cell (no drift from diffs). |
| F22.4e | With two clients, resize follows the last client that resized; the other keeps a correct (scaled) picture. |
| F22.4f | Upload honours the milestone 6 limits; a download path outside the floor, with `..` or a symlink out, is refused (`403`). |
| F22.5a | Telegram and Discord switches each work alone and together; on/off takes effect within 10 s without restart. |
| F22.5b | A message from a user id not on the allowlist gets no answer, reaches no agent and logs one `not-allowed` event. |
| F22.5c | An allowlisted message becomes a Chat post with source `chatbot:<platform>` and is addressed as Feature 17 (`@agent`, `@all`, none = orchestrator); `/steer` is a Steer. |
| F22.5d | Posts to the user, questions and thread replies arrive in the bot chat; agent-to-agent traffic does not; done reports arrive by default and stop when that bot's switch is off. |
| F22.5e | A reply in the bot chat continues the right thread (`in_reply_to`); a question with options shows buttons and a tap answers the card; a second answer for an already answered question is refused with a message. |
| F22.5f | `/floors`, `/use`, `/status`, `/ask`, `/help` work; with several floors each outgoing message names its floor. |
| F22.5g | Text from a forwarded message is typed between the outside-data markers. |
| F22.5h | The Chatbots screen states that messages pass through Telegram's / Discord's servers; tokens are write-only. |
| F22.5i | A long post is split at the platform limit on line breaks; a burst of more than 10 outgoing posts in a minute is merged, and no platform rate-limit error appears in the log during the test. |
| F22.5j | A mission or webhook approval ("Ask me first") is never sent with buttons; a bot reply to it is refused with "approvals are answered in the web UI" and changes nothing; it is still waiting in the web UI's Ask me; `/status` counts it. No approval is granted without the user's answer in the web UI. |
| F22.6a | With no password set the server refuses to serve and says how to set one; `am-server passwd` sets it. |
| F22.6b | After 5 wrong passwords in a minute the IP is locked for 15 minutes; TOTP, when on, is required. |
| F22.6c | A REST write without the CSRF header, and a WebSocket upgrade with another `Origin`, are refused. |
| F22.6d | The server refuses to listen on a non-loopback address without TLS or `--behind-proxy`, and refuses a public (non-RFC 1918) address unless `--behind-proxy` or built-in TLS with `--public` is set; a LAN address with TLS (way A2) starts. |
| F22.6e | Session cookie flags are `HttpOnly; Secure; SameSite=Strict`; idle and absolute timeouts end the session and the socket gets `bye`. |
| F22.6f | Secrets on Linux are in `secrets.enc`; the file is unreadable without the master key; `am-helper secret run` works with it. |
| F22.7a | The server refuses to run as root. |
| F22.7b | (two-user mode) An agent process (`amagent`) cannot read `secrets.enc`, the master key, `server.json` or `sessions.json`. |
| F22.7c | The container runs with a read-only root file system, `cap_drop: ALL` (plus SETUID/SETGID only in two-user mode), `no-new-privileges`, pids/memory/CPU limits; an agent write outside the volumes and `/tmp` fails. |
| F22.7d | API-key variables in the server's environment are logged once as a warning and absent from every agent's environment. |
| F22.7e | The compose file publishes the port on `127.0.0.1` only and mounts no Docker socket. |
| F22.7f | `docs\run-server.md` lets a user go from an empty Linux host to a logged-in floor, including backup and update of the volumes. |
| F22.8a | Each provider of 8.1 can be logged in from the browser's login terminal; the login check then says logged in; the login survives a container re-create (volume). Providers that cannot are listed with the reason. |
| F22.8b | Brief proof, idle/busy and permission-prompt detection pass on Linux for every installed provider (the Feature 15 criteria re-run). |
| F22.8c | Updating the image (new tag, `compose up`) keeps floors, logins, secrets, sessions and settings. |
| F22.8d | A printed login URL shows as a link with copy, and a device code shows large, above the login terminal. |
| F22.8e | OpenCode + GitHub Copilot logs in through the device flow in the login terminal, the login check says logged in, and an orchestrator on it finishes one task end to end. It is the preselected provider for new agents, temps and the orchestrator on the server; the desktop's defaults are unchanged. |
| F22.8f | An OpenCode backend stored as an API-key entry, an `apiKey` in a provider block, or `OPENCODE_API_KEY` in the environment never reaches an agent: the login check shows "API key login not allowed (Feature 13)" and the agent does not start. No Anthropic backend is offered in OpenCode. |
| F22.9a | Meetings screens on the server say "not part of the server build"; meeting commands answer "built without recording"; the composer has no mic button. |
| F22.10a | New empty folder makes `<root>/<name>` (with `git init` when ticked) and opens it as a tab; a name with `/`, `..`, a leading `.` only, an existing name or a symlink out of the root is refused. |
| F22.10b | A clone URL with embedded credentials, `file://` or `ext::` is refused before git runs; no clone log line, event or screen shows a password, token or private key (checked with a test token in the git config). |
| F22.10c | With the deploy key added on a test git server, an SSH clone works with no prompt; the UI shows only the public key and its fingerprint; rotate makes a new key and the old one no longer works. |
| F22.10d | With a credential helper set up in a server terminal, an HTTPS clone of a private repository works; the server never asks for a credential; with none set up the clone fails at once ("authentication failed"), not after a wait. |
| F22.10e | Cancel or a failed clone removes the half-made folder; the 30-minute limit ends a hung clone; progress shows live in the browser. |
| F22.10f | Bots and agents have no command to make or clone a project; only the web UI does. |

## 12. Risks

| Risk | Effect | Answer |
|------|--------|--------|
| Vendor terms forbid or later forbid unattended server use of a subscription (8.3) | account warning or ban; floor stops | user reads terms before go-live (Q1); keep the official CLIs only; one user; guardrails on; no OpenCode on an Anthropic login |
| Headless logins expire or break (setup-token 401 reports, keyring issues) | agents "not logged in" at night | login check before start already exists; the bot sends "provider X not logged in" to the user; spike M14-B00 (3) |
| Prompt injection from the web, a bot or a webhook into agents that skip permissions | agent runs harmful commands | allowlists, outside-data markers, container limits (7), two users, optional egress allowlist, breaker |
| Remote exposure of a control panel that can run commands | full takeover of the server | default loopback + tunnel, argon2 + TOTP, CSRF and Origin checks, lockout, security review in M14-R01 |
| Two front ends drift | features land on one only | one engine, one command type, generated TS types, mockups as the shared source; desktop stays the reference |
| Windows assumptions in the engine (screen markers, paths, shims) | wrong idle detection on Linux | spike first, Linux CI, per-provider pass M14-B08 |
| `engine_backend.rs` refactor (M14-B02) breaks the desktop | regression in the main product | move code without behaviour change, desktop suite and smoke after 14a (M14-T01) |
| Large `api.rs` types that are hard to serialise (handles, `Arc`, paths) | wire gaps | spike item 7; such types get a plain view twin, not a handle on the wire |
| Bot platform outages or rate limits | messages late | queue outbound, merge bursts, browser stays the main control |
| Messages pass through Telegram / Discord | private project text leaves the server | stated on the screen; switch off by default; secrets masked; done reports cut at 1,500 characters |
| OpenCode's Copilot or ChatGPT login breaks between versions (v2 port gap, ChatGPT menu regression) [W] | the priority provider stops logging in | pin the version proven by the spike in `install-clis.sh`; update only after a re-run of F22.8e; Codex on the same ChatGPT plan as the fallback |
| A vendor changes its stand on third-party harnesses (as Anthropic did in 2026) | OpenCode backend cut off | the user reads the terms (Q1); provider order 8.5 keeps official CLIs as fallbacks |
| A deploy key readable by agents | an injected agent can push to that repository | one deploy key per repository, write access only where needed, stated on the key card |

## 13. Proposed text for `CLAUDE.md` (not applied)

Add under `## Features and acceptance criteria`, after Feature 21:

```markdown
22. **Web server front end with chatbot gateway** (proposed 2026-11-19, plan `app\docs\plan-web.md`; milestone 14; user review gate kept)
    - A second front end beside the Windows desktop app, which stays the main product. The Rust engine (`am-core`, `am-engine`, `am-term`) is shared; new crates `am-wire` (wire types), `am-server` (axum REST + WebSocket, binary) and `am-chatbot` (Telegram and Discord); the browser UI is TypeScript in `app\web\`, built from the mockups in `app\design\`.
    - One user on a private server (Linux or Docker). Password (argon2id) with optional TOTP, secure session cookie, CSRF and Origin checks. Default reach: loopback + the user's own tunnel; reverse proxy or built-in TLS optional.
    - Everything the desktop shows and does works in the browser, including live terminals (two watched per connection, as the pane and pop-out), the composer with uploads, chat, Ask me and the board; usable on a phone.
    - Chatbots: Telegram and Discord, each switched on or off without a restart; only allowlisted user ids; messages become Chat posts (Feature 17) and questions get buttons; replies and questions go back to the bot chat.
    - All providers run on the server; each is logged in from a login terminal in the browser; logins live on a volume. Subscription CLIs only, no API keys (Feature 13).
    - Skip-permissions stays on by default (Feature 21), so agents run in a hardened container: non-root, read-only root, dropped capabilities, resource limits, no Docker socket, agents under a separate user from the server's secrets.
    - Meetings and voice recording (Features 18, 19) are off on the server; core features only.
    - Decisions (user, 2026-11-19): single user, private home server with no GPU; Telegram and Discord (either or both); all providers on the server; web is a second front end; engine shared; Linux server or Docker; reached over the private network only; no egress allowlist; snapshot terminal first.
    - Decisions (user, 2026-11-19, round 2): OpenCode is the priority provider on the server, on a non-Anthropic backend (GitHub Copilot first); no Anthropic login in OpenCode. Done reports go to the bots (switch per bot, default on). The bots do not handle approvals: mission and webhook approvals are answered in the web UI only and are never auto-granted. A new empty folder or a git clone can be started from the web UI (deploy key or the user's git config; no credential printed). The same project may exist on the desktop and the server as separate instances; no remote client.
```

Add under `## Priority order`:

```markdown
3. Feature 22 (web server front end, milestone 14) does not depend on the meeting milestones; it is built after milestone 11 unless the user moves it, and its part 14a starts only when no other work is changing `engine_backend.rs`. Its plan and mockups go to the user for review first.
```

Add under `## Specs`:

```markdown
- Web server front end (Feature 22, milestone 14): `app\docs\plan-web.md` (2026-11-19, proposal; crates, wire protocol, terminal stream, chatbots, auth and TLS, container hardening, per-provider headless login and terms check, tasks M14-*, criteria F22.x). Server build and run: `app\docs\run-server.md` (to be written in M14-W01).
```

Add to `### Model reference` nothing: the same roles and models apply. The Frontend Developer writes TypeScript in milestone 14.

## 14. Open questions for the user

Questions Q2-Q12 of revision 1 were answered on 2026-11-19 (section 0, D8-D19). Only these are still open. Each has a default the plan is built on; none blocks the Designer or the spike.

| # | Question | Default |
|---|----------|---------|
| Q1 | (still open) Read the current terms of each provider you will use on the server (8.3) before go-live, above all Anthropic's for running the official Claude Code unattended and from a chat bot, and GitHub's and OpenAI's for OpenCode. | Go-live waits for your yes. Building does not: OpenCode + Copilot is first anyway. |
| Q13 | Way A on your home network: Tailscale (A1: real certificate, works at home and away), or home Wi-Fi/LAN only without Tailscale (A2: local CA you install once on phone and laptop)? | A1, Tailscale. (A2 lets the web UI listen on a LAN address; webhooks of Feature 10 stay on 127.0.0.1 either way.) |
| Q14 | "Skip all approvals" is read as: the bots never show or answer mission and webhook approvals; they wait in the web UI's Ask me until you answer there; nothing is ever auto-approved. Is that right? (The other reading, "approve automatically", is the existing "No approval" setting, which stays off.) | Yes, as read. |
| Q15 | Which subscriptions will you use on the server: a paid GitHub Copilot plan (needed for OpenCode's first backend), a ChatGPT Plus/Pro plan (Codex, or OpenCode's second backend), Claude Pro/Max (official `claude` only)? | Copilot paid plan; others optional. Without Copilot, the order in 8.5 starts at Codex. |
| Q16 | Milestone 14 needs nothing from milestones 10 and 11. Build it after milestone 11 (written order), or before milestone 11 to get the server sooner? | After milestone 11. Either way 14a waits until no other work is changing `engine_backend.rs`. |

## 15. Hand-off

- To the orchestrator (`lead`): this proposal and section 13's text for `CLAUDE.md`; the questions of section 14 for the user.
- After the user approves: Designer M14-D01 and Backend Developer M14-B00 (spike) start side by side; nothing else starts before the spike result.
- Progress: `D:\Koding\AgentMonitor\Progress\Planner-web-2026-11-19.md` (revision 1), `D:\Koding\AgentMonitor\Progress\Planner-web-revision-2026-11-19.md` (revision 2).

### Sources (web, 2026-11-19)

- Claude Code headless and setup-token reports: https://code.claude.com/docs/en/authentication (to check), https://claudeissues.com/issue/84903-claude-code-oauth-token-from-claude-setup-token-returns-401-invalid-bearer-token, https://claudeissues.com/issue/22992-support-device-code-authentication-flow-rfc-8628-for-pro-max-subscription-users, https://codeongrass.com/blog/how-to-run-claude-code-on-a-remote-server/
- Anthropic terms and third-party harnesses: https://www.theregister.com/2026/02/20/anthropic_clarifies_ban_third_party_claude_access, https://venturebeat.com/ai/anthropic-cracks-down-on-unauthorized-claude-usage-by-third-party-harnesses/, https://autonomee.ai/blog/claude-code-terms-of-service-explained/
- Codex: https://developers.openai.com/codex/auth, https://blog.laozhang.ai/en/posts/codex-headless-login
- Gemini CLI: https://geminicli.com/docs/get-started/authentication, https://github.com/google-gemini/gemini-cli/issues/27300
- Antigravity: https://antigravity.google/docs/cli/install, https://discuss.ai.google.dev/t/bug-antigravity-cli-agy-fails-to-persist-authentication-state-in-wsl-2-environment/146059, https://www.codeagentswarm.com/en/guides/antigravity-cli-on-linux
- Cursor: https://cursor.com/docs/cli/reference/authentication, https://forum.cursor.com/t/cli-2026-09-28-login-stores-a-token-the-next-command-rejects-and-headless-runs-hang-on-the-browser-use-plugin/173376
- OpenCode: https://opencode.ai/v2/docs/cli/providers, https://www.mintlify.com/anomalyco/opencode/cli/auth
- OpenCode backends (revision 2): GitHub Copilot support https://github.blog/changelog/2026-01-16-github-copilot-now-supports-opencode/, https://aiengineerguide.com/til/github-copilot-with-opencode/; v2 Copilot login gap https://github.com/anomalyco/opencode/issues/34779; ChatGPT login regression https://github.com/anomalyco/opencode/issues/27905; headless ChatGPT plugin (not used) https://github.com/tumf/opencode-openai-device-auth; site https://opencode.ai/; Zen (API key, pay per use) https://opencode.ai/docs/zen, Go https://opencode.ai/docs/en/go/; local models https://www.mintlify.com/anomalyco/opencode/providers, https://learnopencode.com/en/1-start/04g-ollama, https://jacar.es/en/opencode-with-local-models/; Anthropic removal https://letsdatascience.com/news/anthropic-blocks-opencode-identity-in-claude-3ca723fe, https://falcao.org/posts/anthropic-claude-access-crackdown-ecosystem-fallout/, https://paddo.dev/blog/anthropic-walled-garden-crackdown/; Codex device auth https://developers.openai.com/codex/auth
