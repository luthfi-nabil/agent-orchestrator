# Milestone W2 — `am-server`, Auth/Sessions, & Read-Only Web UI

- **Track:** Web Edition (separate from Desktop `M*`)
- **Goal:** Stand up the `am-server` binary with single-user authentication, session/CSRF/Origin security, WebSocket event streaming, and a read-only browser UI (`app/web/`) that displays live floors, agents, board, and event logs.
- **Prerequisites:** `W1` complete and `W0` mockups approved.

## Scope & Tasks

### `W2-B01` — `am-server` Binary, Auth, & WebSocket Core (Backend Developer)
Create crate `app/crates/am-server`:
- CLI subcommands:
  - `am-server serve` (refuses to start if no password is set or if running as root).
  - `am-server passwd` (sets argon2id password hash in `<state>/server.json`).
  - `am-server check` (validates environment, permissions, root check, API-key env warning, listen-address rules; `--make-cert` for Way A2 local CA).
- HTTP endpoints (`axum` + `tower-http` + `rust-embed` for `app/web/dist/`):
  - `GET /api/health` (`200 { ok, version }`, unauthenticated, no floor info).
  - `POST /api/login` (argon2id + optional TOTP RFC 6238; 5 failures/min per IP → 15 min lockout; logs `auth` events).
  - `POST /api/logout` (session + `X-AM-CSRF`).
- Sessions & security headers:
  - 32-byte random session ID stored hashed in `<state>/sessions.json`, cookie `am_session` (`HttpOnly; Secure; SameSite=Strict; Path=/`), idle 7d / absolute 30d.
  - Per-session `X-AM-CSRF` header required on all REST writes; WebSocket `/ws` upgrade enforces `Origin` match.
  - `Content-Security-Policy`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`.
  - Listen-address guard: refuses non-loopback without TLS or `--behind-proxy`; refuses public non-RFC-1918 without `--behind-proxy` or TLS + `--public`.
- WebSocket `/ws`:
  - Sends `hello` (`protocol: 1`, `server_version`, `floors`, `active`, `limits`, `features: { media: false, chatbots }`) + last-value cache snapshot.
  - Streams `ev { floor, seq, ev }` with 4 MB per-client send-buffer back-pressure cutoff (`bye`) and `resync` handling.
  - Supports floor tab management frames (`open`, `close`, `reopen`, `activate`, `move`) and read-only queries (`read_log`, `read_fleet`).

### `W2-F01` — `app/web/` Scaffold & Read-Only UI (Frontend Developer)
- Scaffold `app/web/` with Vite + TypeScript + Preact; build copies `app/design/styles.css` into `web/dist/` (single source of truth).
- Consume generated wire types from `app/web/src/wire/` (zero hand-written wire types).
- Implement WebSocket client:
  - Protocol version check (`hello.protocol !== 1` → "reload the page").
  - Automatic reconnect with backoff, `reconnecting` banner (`states.html`), and `seq`-gap `resync`.
  - Engine-driven state model (`F22.3d`: UI updates come from engine events, not optimistic local mutations).
- Implement initial screens from `W0` mockups:
  - Login screen (`web-login.html`) with TOTP step and error/lockout feedback.
  - Tab bar (open floors in order, active tab switch, combined notification badge from desktop M17, `server` indicator in page title).
  - Read-only Floor view: agent list (state, provider/model, last tool, tokens, cost, context %, queue count, usage-limit meter).
  - Read-only Board (kanban + plan) and Event log.

### `W2-T01` — Auth, WebSocket, & Read-Only UI Tests (Tester)
- Automated server tests: no-password startup refusal, wrong password + 5-failure lockout, TOTP required when enabled, missing CSRF refused, bad WebSocket `Origin` refused, session expiry sends `bye`, listen-address guard, late-joining client cache hydration, `seq` gap resync.
- Frontend tests (Vitest / Playwright against fake/test server): login flow, tab switching, reconnect banner & resync without page reload.
- Desktop regression check (`F22.0a`).

### `W2-R01` — Code & Auth Review (Reviewer)
- Review auth, session storage, CSRF/Origin checks, headers, and frontend state discipline.

## Acceptance Criteria Covered
- `F22.2c` (Cache hydration & resync)
- `F22.3a`, `F22.3b`, `F22.3d`, `F22.3f` (Login, tab bar, engine-driven state, reconnect)
- `F22.6a`–`F22.6e` (Password, lockout, TOTP, CSRF/Origin, listen-address guard, cookie flags & timeouts)

## Exit Gate
- [ ] Authenticated browser connects over `/ws`, sees live floor state, survives server/network disconnect via `resync`.
- [ ] All auth/CSRF/Origin/lockout tests pass.
- [ ] Desktop suite remains 100% green; Reviewer verdict: MERGE-READY.
