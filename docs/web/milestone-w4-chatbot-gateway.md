# Milestone W4 — Chatbot Gateway (`am-chatbot`: Telegram & Discord)

- **Track:** Web Edition (separate from Desktop `M*`)
- **Goal:** Allow the user to supervise floors, answer agent questions, and receive done reports from Telegram and/or Discord using outbound-only connections, strict user allowlists, and web-UI-only approval boundaries.
- **Prerequisites:** `W3` complete.

## Scope & Tasks

### `W4-B01` — `am-chatbot` Crate & Transport Adapters (Backend Developer)
Create crate `app/crates/am-chatbot` (depends only on `am_engine::host`, never imports `axum`):
- `trait ChatTransport` with two adapters:
  - **Telegram:** Bot API over HTTPS using long polling (`getUpdates`) by default; optional webhook mode reusing Feature 10's `127.0.0.1` listener with `X-Telegram-Bot-Api-Secret-Token` header auth.
  - **Discord:** Outbound gateway WebSocket + REST API (DMs or single allowlisted channel; optional thread-per-question setting).
- Live toggle: switching Telegram or Discord on/off takes effect within 10 s without restarting `am-server`; tokens stored in `FileSecretStore` (write-only).
- Access control & safety:
  - Strict allowlist (Telegram numeric user ID + optional chat ID; Discord user ID + DM/channel ID). Non-allowlisted users get no reply and log a rate-limited `chatbot` `not-allowed` event.
  - Forwarded/quoted third-party messages wrapped in outside-data markers (`<<<webhook-data` / `webhook-data>>>`).
  - Secrets masked via `eventlog::register_mask` before any outbound send.
- Engine & Feature 17 inbox mapping:
  - Inbound user messages → `EngineCommand::ChatPost` with source `chatbot:telegram` / `chatbot:discord`, supporting `@agent`, `@all`, default-to-orchestrator, and `/steer <agent> <text>`.
  - Outbound "You" box posts + thread replies (`<state>/chatbot/map.json`, newest 5,000 mappings) + **Done reports** (per-bot switch, default **on**, prefixed with agent name + card key, truncated to 1,500 chars + web UI link, bursts > 10/min merged into one message). Agent-to-agent traffic never forwarded.
  - **Ask me questions:** Option questions render as Telegram inline keyboard / Discord components calling `AnswerAskChecked` (duplicate answers refused cleanly); free-text questions answered by replying to the message.
  - **Approvals boundary (`D14`):** Mission/webhook approvals ("Ask me first") are **never** sent with buttons, **never** auto-approved, and replies to them are refused with `"approvals are answered in the web UI"`. `/status` and `/ask` show only their count.
  - Commands: `/help`, `/floors`, `/use <name>`, `/status`, `/ask`, `/steer` (explicitly no stop/clear/archive/delete/approve/clone commands).
  - Attachments: inbound files/images within milestone 6 limits stored in floor attachment store; voice notes kept as audio files only (never transcribed); outbound files sent up to platform limit or linked via `/api/floors/{floor}/files`.
  - Formatting & rate limits: platform-safe Markdown conversion, line-break splitting (4,096 Telegram / 2,000 Discord), outbound token bucket, inbound 30 msg/min cap.

### `W4-F01` — Chatbots Settings Screen (Frontend Developer)
- Implement `Chatbots` screen in `app/web/` from `app/design/chatbots.html`:
  - Per-platform enable switch, write-only token input, allowlist IDs, default floor picker, done-report forwarding switch (default on), connection state & last error.
  - Explicit UI notes: (1) approvals are answered in the web UI only, and (2) privacy warning that messages traverse Telegram/Discord servers without E2E encryption.

### `W4-T01` — Fake-Platform Chatbot Integration Tests (Tester)
- Run automated tests against fake local Telegram and Discord HTTP/WS servers covering:
  - Enable/disable within 10 s without restart, alone and together.
  - Allowlist enforcement (`not-allowed` event, silent drop).
  - Addressing, `/steer`, `/floors`, `/use`, `/status`, `/ask`, `/help`.
  - Thread mapping, Ask me button tap + duplicate-answer refusal.
  - Done-report forwarding on/off, 1,500-char truncation, >10/min burst merge, long-message splitting.
  - Approval filtering (no buttons, reply refused, unchanged in web UI Ask me).
  - Forwarded-message outside-data markers.

### `W4-R01` — Code & Security Review (Reviewer)
- Verify allowlist bypass impossibility, approval boundary (`F22.5j`), secret masking, and clean crate boundary (`am-chatbot` has no `axum` or direct floor file writes).

## Acceptance Criteria Covered
- `F22.5a`–`F22.5j` (All chatbot gateway criteria)

## Exit Gate
- [ ] All fake Telegram & Discord integration tests pass.
- [ ] Approvals strictly blocked from bot execution; Reviewer verdict: MERGE-READY.
