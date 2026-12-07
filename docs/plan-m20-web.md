# Milestone M20: Browser-Based Agent Monitor (`am-web` + React/TypeScript/Vite)

Status: **DRAFT FOR USER REVIEW** ("plan first, code later" — no code starts until approved).
Written: 2026-11-26.

---

## 1. Goals & Confirmed Decisions

Build a browser-based Agent Monitor that runs on the **exact same Rust engine** (`am-core`, `am-term`, `am-engine`) as the desktop Iced app, with full operational parity for supervising agent floors from any desktop, tablet, or phone on the LAN.

| Decision | Choice |
|---|---|
| **Deployment mode** | **Docker-first** standalone Linux server (`am-web` crate -> `agent-monitor-web` binary), also runnable natively on Windows/Linux; no Iced dependency |
| **Network access** | LAN access (`--lan` / `--host 0.0.0.0`), token + session cookie auth, WebSocket auth & origin checks |
| **Frontend stack** | React + TypeScript + Vite (embedded into the Rust binary for production via `rust-embed`; Vite dev proxy in dev) |
| **Feature scope** | Full desktop parity **except Meeting Recorder & Meeting Assist** (Features 18 & 19 skipped; `am-engine` compiled with `default-features = false`, omitting `am-media` / Whisper) |
| **Terminal rendering** | `xterm.js` over dedicated WebSocket with raw PTY byte stream, reconnect replay buffer, and **dynamic resize** (fit-to-container, last-active client wins) |

### Non-Goals (M20)
- No Meeting Recorder, Meeting Assist, or local Whisper voice transcription (`am-media` is not linked).
- No simultaneous desktop Iced + web server attached to the **same** project folder (existing `.agentmonitor/.floor.lock` continues to protect single-writer floor ownership).
- No multi-user RBAC or internet-facing TLS termination built into the server (for remote access beyond a trusted LAN, use Tailscale or a reverse proxy with HTTPS).

---

## 2. Architecture & Crate Boundary

```text
┌─────────────────────────────────────────────────────────────────────────┐
│  Browser Clients (Desktop / Tablet / Mobile on LAN)                     │
│  React + TypeScript + Vite SPA                                          │
│  ├─ Control WS (/ws/events)  : Hydrate + FloorEvents ↓, Commands ↑      │
│  ├─ Terminal WS (/ws/term/…) : Binary PTY bytes ↕, Resize JSON ↑        │
│  └─ REST API (/api/…)        : Auth, Tabs, Settings, Uploads, FS Browse │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │ HTTP + WebSocket (Axum)
┌───────────────────────────────▼─────────────────────────────────────────┐
│  crates/am-web  (binary: agent-monitor-web)                             │
│  ├─ auth.rs       : Token check, HttpOnly session cookie, WS tickets    │
│  ├─ hub.rs        : Owns Arc<Engine>, caches per-floor state, fans out  │
│  ├─ routes/       : REST handlers (tabs, settings, uploads, fs browse)  │
│  ├─ ws_events.rs  : /ws/events control & event stream                   │
│  ├─ ws_term.rs    : /ws/term/:floor/:agent PTY byte stream + resize     │
│  └─ static_ui.rs  : Serves embedded app/web/dist/ (or dev proxy hint)   │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │ in-process Rust calls
┌───────────────────────────────▼─────────────────────────────────────────┐
│  crates/am-engine (default-features = false, NO am-media)               │
│  ├─ Engine / Floor / Router / Queue / Guardrails / Limits / Automations │
│  └─ crates/am-term (PtySession: vt100::Parser + raw byte broadcast tap) │
│  └─ crates/am-core (atomic JSON/file protocol, models, settings)        │
└─────────────────────────────────────────────────────────────────────────┘
```

### Mandatory Workspace Rules (from `CLAUDE.md` & `app/docs/architecture.md`)
1. **Layering**: `am-core` -> `am-term` -> `am-engine` -> `am-web` (parallel to `am-app`). Neither `am-core` nor `am-engine` may depend on `am-web` or Axum.
2. **No direct floor file mutation from `am-web`**: All floor state changes go through `Engine` / `EngineCommand`. The only filesystem reads `am-web` performs directly are:
   - `GET /api/fs/browse` (read-only directory listing so LAN browsers can pick project/skill folders), and
   - staging uploaded attachment bytes into a temporary staging dir before passing `AttachmentRef` paths into `EngineCommand::QueueAdd` / `ChatPost` (and streaming existing attachment files for download/preview).
3. **1,000-line file ceiling**: Keep `am-web` split into focused modules (<400 lines each) and keep changes to `am-term/src/session.rs` and `am-engine/src/api.rs` minimal.
4. **Build folders**: Use `CARGO_TARGET_DIR=app\target-<purpose>` during dev/test and delete it when done. Never commit.

### Workspace Layout Additions
Per user direction (2026-11-26), the web application lives in a **separate folder** `D:\Koding\AgentMonitor\web-app\` alongside `D:\Koding\AgentMonitor\app\`, referencing the shared Rust engine crates via relative path dependencies (`../app/crates/am-core`, `../app/crates/am-term`, `../app/crates/am-engine` with `default-features = false`).

```text
D:\Koding\AgentMonitor\
├── app/                        # Existing desktop app (v0.1.0) + shared Rust engine crates
│   └── crates/
│       ├── am-core/            # AM_DATA_DIR override
│       ├── am-term/src/
│       │   ├── session.rs      # hook raw PTY bytes into stream tap
│       │   ├── stream.rs       # NEW: bounded ring buffer (256 KB) + subscriber fan-out
│       │   └── job.rs          # POSIX killpg process-group cleanup on Linux
│       └── am-engine/src/
│           ├── api.rs          # serde derives on non-media command/event/view types
│           └── secrets.rs      # gate keyring to cfg(windows); add FileSecretStore on Linux
└── web-app/                    # NEW separate folder for browser-based Agent Monitor
    ├── Cargo.toml              # standalone crate/binary `agent-monitor-web` (depends on ../app/crates/*)
    ├── Dockerfile              # multi-stage (Node 22 + Rust + slim Linux runtime with tini & CLIs)
    ├── docker-compose.yml      # LAN port 3847, am-data & am-home volumes, /workspaces mount
    ├── .dockerignore
    ├── README.md
    ├── src/
    │   ├── main.rs             # CLI args, token init, Axum startup, graceful shutdown
    │   ├── config.rs           # host, port, lan, token, browse-root, cors origins
    │   ├── auth.rs             # login/logout, HMAC session cookie, one-time WS ticket, rate limit
    │   ├── hub.rs              # Engine owner, FloorCache snapshot store, event broadcaster
    │   ├── dto.rs              # Wire envelopes (ClientMsg, ServerMsg, BootstrapResponse)
    │   ├── routes/
    │   │   ├── mod.rs
    │   │   ├── auth.rs
    │   │   ├── floors.rs       # open, close, reopen, reorder, activate, messages
    │   │   ├── settings.rs     # providers, skipPermissions, ignoreLimit, trust, queueContinue, webhookPort
    │   │   ├── attach.rs       # multipart upload staging + safe download/preview
    │   │   └── fs.rs           # host directory browser (drives/browse-root + subdirs)
    │   ├── ws_events.rs        # /ws/events handler
    │   ├── ws_term.rs          # /ws/term/:floor/:agent handler + dynamic resize coordination
    │   ├── ws_login.rs         # /ws/login/:id in-browser CLI OAuth PTY modal
    │   └── static_ui.rs        # rust-embed SPA fallback serving frontend/dist
    └── frontend/               # NEW React + TypeScript + Vite SPA
        ├── package.json
        ├── vite.config.ts      # dev proxy (/api, /ws -> 127.0.0.1:3847)
        ├── tsconfig.json
        ├── index.html
        └── src/
            ├── main.tsx
            ├── App.tsx
            ├── api/            # REST client, WS control client, TS types matching dto.rs
            ├── store/          # Zustand state (tabs, floors, agents, queues, board, chat, guard, settings)
            ├── components/     # Layout, TabBar, Sidebar, TerminalPane (xterm.js), Composer, Modals
            └── screens/        # Floor, AgentDetail, Chat, Board, AskMe, Guardrails, Providers, Automations
```

---

## 3. Minimal Engine & Terminal Changes

### 3.1 `am-term`: Raw PTY Byte Tap & Replay Buffer (`am-term/src/stream.rs`)
Currently, `PtySession`'s reader thread feeds raw bytes only into `vt100::Parser` (`am-term/src/session.rs:185`), which is required for `am-engine`'s screen-state and submit-proof detection.

To power native 60fps `xterm.js` terminals in the browser without disrupting `vt100::Parser`:
- Add `am-term/src/stream.rs` with `OutputStream`:
  - Bounded `VecDeque<u8>` ring buffer (default **256 KB**) storing the most recent raw PTY output bytes.
  - Fan-out subscriber list (or `tokio::sync::broadcast::Sender<Vec<u8>>` / `std::sync::mpsc` — keeping `am-term` async-runtime-agnostic using lightweight `Vec<std::sync::mpsc::SyncSender<Vec<u8>>>` or a small `Subscription` callback/channel, so `am-term` does not need `tokio`).
  - `subscribe(&self) -> (Vec<u8>, OutputReceiver)` atomically snapshots the replay buffer and registers a live receiver under the same lock (no missed or duplicated bytes between replay and live stream).
  - Slow/lagged subscribers drop cleanly instead of blocking the PTY reader thread.
- In `PtySession`:
  - Push `chunk` into `shared.stream.push(chunk)` right after `p.process(chunk)`.
  - Add `pub fn subscribe_output(&self) -> (Vec<u8>, OutputReceiver)` and `pub fn size(&self) -> (u16, u16)` (returning current `(rows, cols)` from `vt100::Parser::screen().size()`).
  - Existing `write_user(&self, bytes: &[u8])` and `resize(&self, rows: u16, cols: u16)` are already thread-safe and reused directly.
- **Zero regression**: If no web client is subscribed, overhead is one `memcpy` into a 256 KB ring buffer. Desktop `am-app` behavior is unchanged.

### 3.2 `am-engine`: Serializable API Boundary
- Add `#[derive(Serialize, Deserialize)]` (with `#[serde(rename_all = "camelCase")]` or consistent tagging `#[serde(tag = "type", content = "data")]`) to `EngineCommand`, `EngineEvent`, `FloorEvent`, `GuardCommand`, `GuardView`, `FloorView`, `BoardView`, `PlanView`, `QueueView`, `ChatEvent`, `MemoryEvent`, `SkillsView`, `ActivityPage`, `AutomationsEvent`, `LoginResult`, `BriefTestResult`, `ErrorView`, `ClearEvent`, `MessageRecord`, `TabInfo`, `OpenError`, `RestoredTab`, etc.
- **Redacted secrets safety**:
  - `Redacted` implements `Deserialize` (so `SecretSave` can receive a secret from an authenticated client), **never** implements `Debug` with plaintext, and is **not** generically `Serialize` — only `EngineEvent::WebhookSecret` explicitly serializes its value for the one-time reveal dialog.
- **Meeting variants**: Under `#[cfg(feature = "media")]` or ignored by `am-web` (if a client sends any meeting command, `am-web` rejects it with `400` / `unsupported_in_web`).
- **Engine hook binary**: `EngineConfig::hook_exe` still resolves `am-helper` (`crate::helper::hook_program()`), so Claude Code hooks work identically when launched from `agent-monitor-web` (both on Windows and in Linux Docker, where `am-helper` is placed beside `agent-monitor-web` in `/usr/local/bin/`).

### 3.3 Linux & Docker Compatibility (Engine & Terminal)
A scan of `am-core`, `am-term`, and `am-engine` shows the codebase is already mostly cross-platform (`single_instance.rs` and `am-term/src/job.rs` already have `#[cfg(windows)]` guards). Five concrete Linux/Docker items are needed:
1. **Secrets store off Windows (`am-engine/Cargo.toml`, `am-engine/src/secrets.rs`)**:
   - Currently `keyring = { version = "3", features = ["windows-native"] }` is an unconditional dependency, which fails on Linux/Docker (no Windows Credential Manager and no D-Bus/gnome-keyring inside headless containers).
   - Gate `keyring` under `[target.'cfg(windows)'.dependencies]`.
   - On non-Windows (`#[cfg(not(windows))]`), implement `FileSecretStore` behind the existing `SecretStore` trait: stores secrets in `$AM_DATA_DIR/secrets.enc` (mode `0600`), encrypted with ChaCha20-Poly1305 / AES-256-GCM using a key from `AM_SECRETS_KEY` env var or an auto-generated `$AM_DATA_DIR/.secrets-key` (mode `0600`). Log masking and `secret run` continue working unchanged.
2. **Data directory override (`AM_DATA_DIR`)**:
   - Support `AM_DATA_DIR` env var in `am-core` path resolution (falling back to `%APPDATA%\AgentMonitor` on Windows and `$XDG_CONFIG_HOME/AgentMonitor` on Linux) so Docker mounts one persistent `/data` volume holding `app.json`, `limits.json`, `automations/`, `secrets.enc`, and `web-token`.
3. **Process-tree cleanup on Linux (`am-term/src/job.rs`)**:
   - On Windows, `SessionJob` uses Job Objects to kill an agent's whole process tree. On Linux, spawn PTY children in their own process group (or rely on `portable-pty` session leader `setsid`) and send `SIGKILL` to `-pgid` on stop/drop, paired with `tini` as PID 1 in Docker to reap any orphaned grandchildren cleanly.
4. **Provider CLI paths & `LoginInTerminal` in Docker (`am-engine/src/provider_login.rs`)**:
   - Audit `cmd.exe` / Windows-only shell invocations in `provider.rs` and `provider_login.rs` to ensure `#[cfg(unix)]` uses `sh -c` / direct exec.
   - `LoginInTerminal` cannot pop open a host desktop terminal window inside Docker: `am-web` handles `LoginInTerminal` by spawning an interactive `PtySession` for the provider's login command and streaming it over `/ws/login/:id` to an in-browser `xterm.js` modal so the user can copy the OAuth URL / paste the device code directly from any LAN browser.
5. **Claude trust-folder path normalization (`am-engine/src/trust.rs`)**:
   - On Linux, `HOME` is used (`$HOME/.claude.json`) with POSIX paths (`/workspaces/...`) rather than Windows `%USERPROFILE%` + dual `\`/`/` spellings.

---

## 4. LAN Networking, Security, Auth & Docker Packaging (`am-web`)

### 4.1 CLI & Configuration
```text
agent-monitor-web [OPTIONS]
  --host <IP>        Bind address (default: 127.0.0.1; use 0.0.0.0 or --lan for LAN)
  --lan              Shorthand for --host 0.0.0.0 (prints LAN URLs + auth token on startup)
  --port <PORT>      HTTP/WS port (default: 3847)
  --token <SECRET>   Override access token (else loaded/generated in %LOCALAPPDATA%\AgentMonitor\web-token)
  --rotate-token     Generate a new random 32-byte hex token and save it
  --allow-origin <U> Additional allowed Origin for dev (e.g. http://localhost:5173)
  --no-open          Do not auto-open browser on localhost startup
```
- **Token persistence**: On first run, generate 32 random bytes (base64url / hex) via `getrandom`, save to `%LOCALAPPDATA%\AgentMonitor\web-token` (owner-only permissions), and print the local + LAN URLs (e.g. `http://192.168.1.x:3847`) and token on stdout.
- **Webhook listener**: Continues to use `am-engine`'s existing `webhook_server` on `127.0.0.1:<webhook_port>` (configurable in Automations settings), completely independent of `am-web`'s UI port.

### 4.2 Authentication & Origin Protection
1. **Login**: `POST /api/auth/login` with `{ "token": "..." }` (constant-time compare via `subtle::ConstantTimeEq`).
   - Rate-limited: max 10 failed attempts per IP per 5 minutes -> `429 Too Many Requests`.
   - On success: sets `HttpOnly; SameSite=Lax; Path=/` session cookie signed with an in-memory per-boot HMAC-SHA256 key (or persisted secret).
2. **Session check / logout**: `GET /api/auth/me` (returns `{ authenticated: true }`), `POST /api/auth/logout` (clears cookie).
3. **WebSocket auth**:
   - Browser WebSockets send the `HttpOnly` session cookie automatically on same-origin upgrades; server validates the cookie **and** checks the `Origin` header matches the `Host` (or `--allow-origin` in dev) to prevent Cross-Site WebSocket Hijacking (CSWSH).
   - Also supports a short-lived (30 s, single-use) ticket from `POST /api/auth/ws-ticket` for non-cookie clients/tests.
4. **LAN Banner**: When bound to a non-loopback address, log a clear notice that traffic is unencrypted HTTP on the LAN and recommend Tailscale/reverse-proxy TLS for untrusted networks.

### 4.3 Docker Packaging, Volumes & Provider CLIs
Agent Monitor runs **subscription CLIs** inside PTYs (no API keys, Feature 13). Running in Docker cleanly requires:

1. **Multi-stage `app/Dockerfile`**:
   - **Stage 1 (`node:22-slim`)**: `npm ci && npm run build` in `app/web/` -> produces `app/web/dist/`.
   - **Stage 2 (`rust:1.85-bookworm`)**: compiles `cargo build --release -p am-web -p am-helper` (with `am-web` embedding `app/web/dist/` via `rust-embed`, and `am-engine` with `--no-default-features` so no `am-media`/Whisper/Iced deps are built).
   - **Stage 3 (`debian:bookworm-slim`)**:
     - Installs runtime essentials: `tini`, `git`, `ripgrep`, `curl`, `ca-certificates`, `bash`, `openssh-client`, Node.js 22 LTS.
     - Installs Linux subscription CLIs: `@anthropic-ai/claude-code`, `opencode-ai` (or official `opencode` Linux binary), `@openai/codex`, `@google/gemini-cli` (selectable via build args so the image stays lean). *(Note: `antigravity`/`agy` is included only if a Linux CLI binary is available; otherwise Linux-supported providers work out of the box.)*
     - Copies `agent-monitor-web` and `am-helper` into `/usr/local/bin/`.
     - Runs as non-root user `am` (`UID 1000`, configurable) with `ENTRYPOINT ["/usr/bin/tini", "--"]` and `CMD ["agent-monitor-web", "--lan", "--port", "3847", "--browse-root", "/workspaces"]`.
     - `HEALTHCHECK` against `GET /api/health` (unauthenticated `{ "ok": true }`).
2. **`app/docker-compose.yml`**:
   - Exposes `3847:3847` (UI/API/WS) and optionally `127.0.0.1:4847:4847` (webhooks).
   - **Persistent volumes**:
     - `am-data:/data` (`AM_DATA_DIR=/data` -> `app.json`, `limits.json`, `automations/`, `secrets.enc`, `web-token`)
     - `am-home:/home/am` (persists CLI subscription logins: `~/.claude`, `~/.claude.json`, `~/.config/opencode`, `~/.local/share/opencode`, `~/.codex`, `~/.gemini`, plus git config)
     - Host projects bind-mounted to `/workspaces` (e.g. `D:/Koding:/workspaces`), or a named Linux volume for faster git/build I/O on Docker Desktop for Windows.
   - Optional env vars: `AM_WEB_TOKEN`, `AM_SECRETS_KEY`, `TZ`.
   - `stop_grace_period: 15s` so `SIGTERM` triggers `Engine::shutdown()` cleanly and flushes `app.json`/queues.
3. **First-time CLI login inside Docker**:
   - Open the browser UI on LAN -> **Providers & Settings** -> click **Login** next to Claude / OpenCode / Codex / Gemini -> an in-browser `xterm.js` modal runs the CLI's login command inside the container (`/ws/login/:id`), shows the OAuth URL/code, and saves credentials into the persistent `am-home` volume.

---

## 5. Server State Hub, REST API & WebSocket Protocol

### 5.1 State Hub (`am-web/src/hub.rs`)
Because `am-engine` pushes incremental `FloorEvent`s to a single `UnboundedReceiver<FloorEvent>`, `am-web` wraps `Engine` in a `StateHub`:
- Single background Tokio task reads `FloorEvent`s from `Engine`:
  - Updates `RwLock<HashMap<FloorId, FloorCache>>` holding the latest:
    - `floor: Option<FloorView>`
    - `guard: Option<GuardView>`
    - `board: Option<BoardView>`
    - `plan: Option<PlanView>`
    - `automations: Option<AutomationsEvent>`
    - `queues: HashMap<String, QueueView>` (per agent)
    - `logs: VecDeque<LogEvent>` (capped at 500 newest events)
    - `unread: ChatUnread`
  - Broadcasts the event to all connected `/ws/events` clients (excluding `EngineEvent::Terminal` which is unnecessary when `/ws/term` streams raw PTY bytes directly).
- On browser load or WebSocket reconnect, the client fetches `GET /api/bootstrap` (or receives an initial `Hydrate` frame) containing:
  - Open tabs (`Engine::floors()`), `active_floor`, `recently_closed`, `recent_folders`
  - Global settings (`provider_settings`, `skip_permissions`, `ignore_limit`, `trust_folders`, `queue_continue_on_failure`, `webhook_port`, `webhook_listener`)
  - Cached `FloorCache` snapshots for every open floor (including tab notification counts: open asks, chat unread, failed queue items, breaker trips).

### 5.2 REST Endpoints
| Method & Path | Purpose |
|---|---|
| `GET /api/health` | Unauthenticated liveness probe (`{ "ok": true }`) for Docker `HEALTHCHECK` |
| `POST /api/auth/login`, `POST /api/auth/logout`, `GET /api/auth/me` | Session authentication |
| `GET /api/bootstrap` | Full initial state: tabs, global settings, all cached floor snapshots |
| `POST /api/floors/open` | `{ path }` -> `Engine::open_folder` -> returns `TabInfo` or `OpenError` |
| `DELETE /api/floors/:floor` | `Engine::close_floor` (query `?force=true` or confirm in UI when agents active) |
| `POST /api/floors/reopen` | `Engine::reopen_closed` |
| `POST /api/floors/reorder` | `{ from, to }` -> `Engine::move_floor` |
| `POST /api/floors/:floor/activate` | `Engine::activate` |
| `GET /api/floors/:floor/agents/:agent/messages` | `Engine::messages(floor, agent)` |
| `PUT /api/settings/providers` | `Engine::set_provider_settings` |
| `PUT /api/settings/skip-permissions` | `{ provider, model, skip }` or bulk per provider |
| `PUT /api/settings/ignore-limit` | `{ provider, model, ignore }` |
| `PUT /api/settings/general` | `trustFolders`, `queueContinueOnFailure`, `webhookPort` |
| `POST /api/floors/:floor/attachments` | Multipart file/image upload -> stages to temp dir (enforcing 25 MB/file, 100 MB/msg limits) -> returns `AttachmentRef`s |
| `GET /api/floors/:floor/attachments` | Safe download/inline preview of floor-owned attachment paths (path-traversal guarded to floor root only) |
| `GET /api/fs/browse?path=...` | Host directory listing (Windows drive roots when `path` omitted; subdirectories + `isGitRepo` / `hasAgentMonitor` badges) |

### 5.3 Control WebSocket (`/ws/events`)
- **Client → Server**:
  - `{ "type": "command", "floor": "<floorId>", "cmd": <EngineCommand> }` -> dispatches `Engine::send(floor, cmd)`
  - `{ "type": "ping" }` -> `{ "type": "pong" }`
- **Server → Client**:
  - `{ "type": "event", "floor": "<floorId>", "event": <EngineEvent> }`
  - `{ "type": "tabs", "tabs": [...], "active": "...", "recentlyClosed": [...] }` (broadcast after open/close/reorder/activate)
  - `{ "type": "settings", ... }` (broadcast after any global setting mutation so multiple LAN clients stay in sync)
  - `{ "type": "error", "message": "..." }`

### 5.4 Terminal WebSocket (`/ws/term/:floor/:agent`)
- **Connect**:
  1. Look up `Engine::terminal(floor, agent)`. If `None` (agent stopped/archived), send `{ "type": "status", "running": false }` and wait/close cleanly.
  2. Call `pty.subscribe_output()` to get `(replay_bytes, rx)` and current `(rows, cols)`.
  3. Send text frame `{ "type": "init", "cols": cols, "rows": rows, "exited": pty.is_exited(), "exitCode": pty.exit_code() }`.
  4. Send binary frame with `replay_bytes` (chunked at 64 KB if large).
- **Live streaming**:
  - Server → Client: binary frames of raw PTY output bytes (coalesced over ~16 ms / 60fps window to keep LAN bandwidth smooth).
  - Client → Server:
    - Binary frame: raw UTF-8 keystrokes / paste bytes -> `pty.write_user(&bytes)`.
    - Text JSON frame `{ "type": "resize", "cols": c, "rows": r }`: clamped to sane bounds (`cols: 20..500`, `rows: 5..200`), debounced on client (100 ms), calls `pty.resize(r, c)`, and broadcasts `{ "type": "resized", "cols": c, "rows": r }` to other clients attached to the same terminal (**last-active client wins**).
- **Agent restart handling**: When an agent is restarted (`RestartAgent` / `ClearAgent`), `PtySession` is replaced; the server detects EOF on the old `rx` and sends `{ "type": "reattach" }` so the browser cleanly reconnects `/ws/term/:floor/:agent` to the new PTY.

---

## 6. Frontend Architecture (`app/web/`)

### 6.1 Stack & Tooling
- **React 19 + TypeScript (strict) + Vite**
- **Styling**: Tailwind CSS v4 (dark-first palette matching Agent Monitor's theme, CSS variables for status colors).
- **Terminal**: `@xterm/xterm` + `@xterm/addon-fit` + `@xterm/addon-web-links` + `@xterm/addon-webgl` (with canvas fallback).
- **Markdown**: `react-markdown` + `remark-gfm` (sanitized, no raw HTML execution) for Chat, Ask Me, Board plan (`board.md`), and Memory/Handoff views.
- **State**: Zustand store with a single WS dispatcher applying `FloorEvent`s to normalized per-floor slices; automatic exponential-backoff WS reconnect + `/api/bootstrap` re-hydration.
- **Icons**: `lucide-react`.

### 6.2 Layout & Responsive Design (Desktop + LAN Tablet/Mobile)
- **Top Tab Bar**: Open folder tabs with combined notification badge (tooltip breakdown: open asks, unread chat, failed queues, breaker alerts), pinned close (`×`) button (M17 parity), `+` button (opens host Folder Browser modal + Recent Folders + Reopen Closed), and global connection/auth indicator.
- **Left Sidebar** (collapsible drawer on narrow screens `< 768px`):
  - Floor navigation: **Floor (Agents)**, **Chat**, **Board & Plan**, **Ask Me** (with badge), **Guardrails & Log**, **Automations**, **Providers & Settings**.
  - Quick agent list with live state dot, queue count, and jump-to-terminal.
- **Screens (Full Parity minus Meetings)**:
  1. **Floor / Agents**: Active & archived agent cards/rows (state, provider, configured vs. detected model, tokens/cost/context%, skip-permissions badge, pause/breaker chips, queue count), Temp agents switch + cap + held spawn requests (Start / Discard), New Agent modal, Edit Agent modal, Archive / Restore / **Remove Archived** (with confirmation modal, M18 parity), Restart, Clear (with stage progress).
  2. **Agent Detail**:
     - **Terminal + Composer** (primary view): `xterm.js` pane with FitAddon + dynamic resize, connection indicator, and docked Composer below (**Send** vs **Steer** mode toggle, Up/Down **Prompt History** recall, drag/paste/pick **Attachments** uploaded via `/api/floors/:id/attachments` + folder path picker, editable chips).
     - **Queue tab**: Ordered open items + recent finished, position, preview, state, failure reason, **Copy**, **Edit**, **Cancel**, **Reorder** (Up/Down/Top), **Pause/Resume**, **Retry** (with M16 non-blocking failed queue support).
     - **Activity tab**: Timeline of turns & expandable tool calls, kind/failed filters, search, Load Older pagination, Partial badge, `activityOn` toggle.
     - **Memory & Handoff tab**: `memory.md` (Rules + Notes), `handoff.md` sections, archive list + viewer, Compact button, memory cap setting.
     - **Skills tab**: Installed skills list, support note, Install (via host Folder Browser) & Remove.
     - **Messages tab**: Per-agent inbox/outbox delivery history (`Engine::messages`).
  3. **Shared Chat**: Two boxes (**You** and **Done reports**), unread markers, thread drawer, markdown rendering, attachment previews/downloads, recipient picker (`lead`, specific agents, `all` with confirm setting), inline question answering synced with Ask Me.
  4. **Task Board & Plan**: Kanban columns (`todo`, `doing`, `blocked`, `done`), Create/Edit/Move cards, key prefix setting, plus `board.md` read-only plan viewer & revert history.
  5. **Ask Me**: Open & answered questions (`humanQA` + chat questions), single/multi-select options with recommended badge, free-text reply, delivery proof status, Resend Answer.
  6. **Guardrails & Event Log**: Orchestrator banner (with quick action buttons), Usage Limits meters (Claude, Antigravity groups, OpenCode Go, etc. with Refresh + warn/pause thresholds), Floor & per-agent Token Budgets (rolling 5h / daily, Resume / Raise), Circuit Breaker rules & trip history + Reset, live filterable Event Log.
  7. **Providers & Settings**: Provider list (`claude`, `antigravity`, `gemini`, `codex`, `cursor`, `opencode`, `opencode-go`, `custom`), launch command, permission flag, default model, **`$models` arg config**, **CLI env vars** (M15 parity), per-model **Skip Permissions** & **Ignore Limit** toggles, Test Login / Test Brief, Trust Folders toggle, Non-blocking Failed Queue toggle, Orchestrator default provider/model.
  8. **Automations & Connections**: Missions (add/edit/remove, pending due Run Now / Skip), Webhooks (add/edit/remove, URL, Rotate, one-time Reveal secret modal, listener status & port), Secrets (write-only save/delete), Approval mode (`Ask me first` / `No approval`) + waiting approvals.

---

## 7. Phased Execution Plan

Each phase ends in a runnable, testable increment.

### Phase 1 — Backend Foundation (`am-term` + Linux/Docker engine compat + `am-engine` serde + `am-web` core)
- **M20-B1 (`am-term`)**: Add `stream.rs` (256 KB ring buffer + subscriber fan-out) and wire into `PtySession::spawn`, `subscribe_output()`, `size()`. Add POSIX process-group cleanup (`killpg`) in `job.rs` for Linux. Unit tests for replay + live stream + slow-subscriber non-blocking + resize.
- **M20-B2 (`am-engine` & `am-core`)**:
  - Gate `keyring` to `cfg(windows)` and add `FileSecretStore` (`$AM_DATA_DIR/secrets.enc`, mode `0600`) for Linux/Docker.
  - Add `AM_DATA_DIR` override and audit `provider.rs` / `provider_login.rs` / `trust.rs` for Linux paths/shells.
  - Add serde derives on non-media `api.rs` / `api/board_guard.rs` types (preserving `Redacted` safety).
  - Verify `cargo check -p am-engine --no-default-features` builds cleanly on both Windows and Linux.
- **M20-B3 (`am-web` core)**: Create `crates/am-web` with CLI/config (`--lan`, `--browse-root`, `AM_DATA_DIR`, `AM_WEB_TOKEN`), LAN token + HMAC cookie auth + Origin check + rate limiter, `GET /api/health`, `StateHub` wrapping `Arc<Engine>`, `/api/bootstrap`, `/api/floors/*`, `/api/fs/browse`, `/ws/events`, `/ws/term/:floor/:agent` (with dynamic resize & reattach), and `/ws/login/:id` (in-browser CLI OAuth login modal for Docker). Integration tests using Axum test router + fake provider.

### Phase 2 — Remaining Backend Endpoints & Docker Packaging (`am-web`)
- **M20-B4 (`am-web` settings, attachments & Docker)**: Add `/api/settings/*` (providers, skip-permissions, ignore-limit, general), multipart attachment upload/staging + size-limit enforcement + safe download/preview, `rust-embed` static UI serving (`app/web/dist`), plus multi-stage `app/Dockerfile`, `app/docker-compose.yml`, and `.dockerignore`. Integration tests for auth rejection, path traversal rejection, upload limits, and settings round-trip.

### Phase 3 — Frontend Core Shell, Floor, Terminal, Composer & Queue (`app/web`)
- **M20-F1 (Scaffold & Auth)**: Vite + React + TS + Tailwind setup, API/WS clients with auto-reconnect + hydration, Login screen, responsive Shell + Tab Bar (with combined notifications & pinned close button) + host Folder Browser modal.
- **M20-F2 (Floor & Agents)**: Agents list (active + archived), Create/Edit/Remove Archived modals, Temp toggle/cap/held requests, Restart/Clear controls.
- **M20-F3 (Live Terminal, Composer & Queue)**: `xterm.js` terminal pane with FitAddon + debounced dynamic resize + reconnect replay, Composer (Send/Steer, attachments upload, prompt history Up/Down), Queue panel (copy, edit, cancel, reorder, pause/resume, retry).

### Phase 4 — Remaining Frontend Screens (`app/web`)
- **M20-F4 (Chat, Board & Ask Me)**: Shared Chat (`You` + `Done reports`, threads, markdown, attachments), Kanban Board + `board.md` viewer, Ask Me tab.
- **M20-F5 (Agent Inspection & Guardrails)**: Agent Activity Log, Memory/Handoff/Archives, Skills, Messages, Guardrails (Usage Limits meters, Budgets, Breaker, Banner) + Event Log.
- **M20-F6 (Providers & Automations)**: Providers Settings screen (incl. `opencode-go`, `$models`, CLI env, per-model skip/ignore-limit, Test Login/Brief) and Automations/Webhooks/Secrets screen.

### Phase 5 — Verification, Polish & Review
- **M20-T1 (Tester)**: End-to-end verification across all acceptance criteria (`am-term`, `am-engine --no-default-features`, `am-web` integration tests, frontend `tsc --noEmit` + Vitest/Playwright smoke tests, manual LAN + resize check).
- **M20-R1 (Reviewer)**: Security & code review (auth, Origin/CSWSH, path traversal on `/api/fs/browse` & attachments, `Redacted` leakage, `am-app` desktop regression check).

---

## 8. Acceptance Criteria

- **AC-1 (Standalone binary, no Iced/media)**: `cargo build -p am-web` succeeds without Iced or `am-media` / Whisper; `agent-monitor-web` starts and manages floors using `am-engine`.
- **AC-2 (LAN access & auth)**: `--lan` binds `0.0.0.0`, prints LAN URL + token; unauthenticated HTTP/WS requests return `401`; valid token sets `HttpOnly` session cookie; invalid `Origin` on WS upgrade is rejected; login endpoint rate-limits brute force.
- **AC-3 (State hydration & multi-client sync)**: Reloading the browser or opening a second LAN device hydrates tabs, agents, queues, board, chat, guardrails, and settings immediately; changes from one client reflect live in all others.
- **AC-4 (Live `xterm.js` terminal + replay)**: Terminal renders ANSI output smoothly, accepts keyboard input and paste via `write_user`, replays recent output on reconnect, and reattaches cleanly after `RestartAgent` / `ClearAgent`.
- **AC-5 (Dynamic resize)**: Resizing the browser viewport or terminal pane sends debounced resize to `PtySession::resize`, updates the PTY dimensions, and syncs across viewers (last-active client wins) without breaking `am-engine` screen/submit-proof detection.
- **AC-6 (Tabs & host folder browser)**: Users can browse host directories from a LAN browser, open/close/reopen/reorder floor tabs, and see combined tab notification badges with the close button always visible.
- **AC-7 (Agent lifecycle)**: Create, edit, archive, restore, remove archived (with confirmation), restart, clear, and temp agent controls all work and persist across server restart.
- **AC-8 (Composer, attachments & queue)**: Send/Steer, prompt history recall, multipart image/file upload (with 25 MB/file & 100 MB/msg limits) + download, and full queue management (copy, edit, cancel, reorder, pause/resume, retry, non-blocking failed queue) work end-to-end.
- **AC-9 (Chat, Board, Ask Me)**: Shared chat boxes (`You` / `Done reports`), threads, Kanban CRUD, `board.md` viewer, and Ask Me answering (synced with chat & card delivery status) work end-to-end.
- **AC-10 (Inspection & Guardrails)**: Activity Log, Memory/Handoff/Archives, Skills, Usage Limits meters, Budgets, Circuit Breaker controls/banner, and Event Log all work.
- **AC-11 (Providers & Automations)**: Full Providers settings (including `opencode-go`, `$models`, CLI env, per-model skip-permissions & ignore-limit, Test Login/Brief) and Automations (Missions, Webhooks with one-time secret reveal, write-only Secrets) work and persist in `app.json`.
- **AC-12 (Desktop zero regression)**: Existing `am-core`, `am-term`, `am-engine`, and `am-app` test suites continue to pass unchanged on Windows.
- **AC-13 (Docker build, Linux runtime & persistence)**: `docker compose up --build` builds the multi-stage Linux image (`am-web` + `am-helper` + embedded React SPA), passes `GET /api/health`, persists `app.json`/secrets/CLI logins across container restarts via volumes, runs provider CLIs in Linux PTYs (including in-browser `/ws/login` flow), and shuts down cleanly on `SIGTERM`.

---

## 9. Build & Run (Planned)

- **Docker (recommended / primary)**:
  ```bash
  cd app
  docker compose up --build -d
  # Check startup logs for the LAN URL and access token (or set AM_WEB_TOKEN in .env)
  docker compose logs -f agent-monitor-web
  ```
- **Local Development (hot reload)**:
  1. `cargo run -p am-web -- --lan --allow-origin http://localhost:5173`
  2. `cd app/web && npm install && npm run dev -- --host`
- **Native single binary (Windows or Linux)**:
  1. `cd app/web && npm run build` (outputs `app/web/dist/`)
  2. `cargo build --release -p am-web -p am-helper`
  3. `agent-monitor-web --lan --port 3847`

---

## 10. Open Questions for User Review

1. **Provider CLIs & toolchains inside the Docker image**: Which provider CLIs should be pre-installed in the Dockerfile by default (e.g. **Claude Code + OpenCode**, or also Codex & Gemini CLI)? And do your agents need extra dev toolchains inside the container (e.g. Rust/Cargo, Python, Go), or Node + Git only?
2. **Project folder mounting (`/workspaces`)**: Bind-mount your host projects folder (e.g. `D:\Koding:/workspaces`) so edits appear directly on Windows, or use a Linux Docker volume (faster builds/git, synced via git push/pull)? (Compose can default to bind-mount with a commented volume option.)
3. **UI Mockups**: Go through Designer HTML mockups first, or jump straight to Phase 1–4 implementation using the existing desktop Agent Monitor layout/theme once you approve the plan?
