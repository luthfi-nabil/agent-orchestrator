# Milestone W3 — Live Terminal, Full Floor Control, & Project Management

- **Track:** Web Edition (separate from Desktop `M*`)
- **Goal:** Deliver full interactive control from the browser (desktop + 360 px mobile): live 20 fps terminal streaming & input, composer with uploads, all floor screens (including M14–M17 desktop parity), provider login terminal, and creating/cloning projects from the UI.
- **Prerequisites:** `W2` complete.

## Scope & Tasks

### `W3-B01` — Terminal Pump, Uploads/Downloads, & Folder Browser (Backend Developer)
- Per-connection terminal pump on `/ws` supporting 2 slots (`main`, `extra`):
  - Initial `TermFrame::Full` (run-length styled cells, cursor, scroll offset, title) from `PtySession::snapshot()`.
  - Incremental `TermFrame::Rows` diffs at max 20 fps per slot; slow sockets skip frames rather than queuing.
  - `term_in` (UTF-8 / base64 → `PtySession::write_user`, pauses queue delivery for 2 s), `resize` (last-resizer owns PTY size), `scroll` (`history_rows`).
- REST endpoints:
  - `POST /api/floors/{floor}/uploads` (multipart, milestone 6 limits: 25 MB/file, 100 MB total → `AttachmentRef`).
  - `GET /api/floors/{floor}/files?path=` (canonicalized path containment inside floor; refuses `..` and symlinks out with `403`).
  - `GET /api/browse?path=` (directory listing strictly inside `AM_PROJECTS_ROOT`).

### `W3-B02` — New Empty Folder & Git Clone APIs (Backend Developer)
- `POST /api/projects/new` (`{ name, git_init }`): validates folder name (no `/`, `..`, symlink escape, ≤ 64 chars), creates under `AM_PROJECTS_ROOT` as `amagent`, runs `git init -b main` when ticked.
- `POST /api/projects/clone` (`{ url, name?, branch?, auth: "ssh-key" | "git-config" }`):
  - Refuses URLs with embedded credentials (`user:pass@`), `file://`, and `ext::`.
  - Runs `git clone` as `amagent` in its own process group with `GIT_TERMINAL_PROMPT=0`, `GIT_ASKPASS=/bin/false`, 30-min timeout, cancel support, and half-made folder cleanup on failure/cancel.
  - Streams masked progress via `ServerFrame::Clone` on `/ws` and logs `project` events.
- `GET/POST /api/git/ssh-key`: creates/rotates ed25519 deploy key at `/home/amagent/.ssh/am_deploy_ed25519` (mode `0600`), exposes **only** public key and fingerprint.

### `W3-F01` — Terminal Renderer, Full Screens, & Mobile Layouts (Frontend Developer)
- `<canvas>` terminal renderer consuming `TermFrame::Full` and `TermFrame::Rows`, with select-to-copy, bracketed paste, and shared key-table encoding (`am-wire`), plus 2-slot support (main pane + pop-out).
- Interactive screens matching desktop parity (including M14–M17 features):
  - **Composer:** Send / Steer toggle, file/image upload chips, Up/Down prompt history recall (M14.2), no mic button (`F22.9a`).
  - **Queue:** Order, source, preview, age, state, edit/cancel/reorder/pause/resume, Copy button (M14.4), non-blocking failed item display + Retry (M16).
  - **Chat (Feature 17):** "You" and "Done reports" boxes, addressing (`@agent`, `@all`), markdown, threads, inline Ask me answers, attachment downloads.
  - **Ask me:** Option buttons, multi-select, free-text answers, sync with Chat and Board.
  - **Board:** Full kanban + orchestrator plan view.
  - **Agent form:** Create/archive/restore/clear/restart agents, server default provider (`opencode-go` / `opencode`).
  - **Providers screen:** Config (`command`, `modelArgs` `$models`, `cliEnv`, `skipFlag`, per-model skip-permissions & ignore-limit) + **Login terminal** modal with clickable URL + Copy and large device-code banner (`provider-login.html`).
  - **Guardrails, Activity, Automations & Connections, Server Settings:** Full controls + "agents run with skip-permissions inside this container" banner + "not part of the server build" notice for Meetings (`F22.9a`).
  - **Tab bar `+` menu (`web-new-project.html`):** Open folder, New empty folder, Clone repository (live progress, cancel, deploy-key card), close-button visibility & combined tab badges (M17).
  - **Mobile (360 px):** Responsive Floor (list → detail), Chat, and Ask me without horizontal scroll (`web-mobile.html`).

### `W3-T01` — Terminal, Upload, Clone, & UI Tests (Tester)
- Terminal diff accuracy test (10-minute output stream matches `snapshot()` cell-for-cell), 2-slot watch, 2-client resize behavior, key/paste delivery + 2 s queue pause.
- Upload size limits & `403` path-escape/symlink tests.
- Local git server tests for New Folder & Clone (name validation, credential URL refusal, SSH deploy key + rotate, HTTPS fail-fast, cancel cleanup, secret masking).
- Responsive 360 px layout checks and screen-by-screen spot check against desktop fake floor.

### `W3-R01` — Code & Security Review (Reviewer)
- Focus on path-traversal containment, git clone command safety, secret masking, and terminal memory/back-pressure bounds.

## Acceptance Criteria Covered
- `F22.3c`, `F22.3e` (Full screen parity & 360 px mobile)
- `F22.4a`–`F22.4f` (Terminal streaming, input, 2 slots, zero drift, multi-client resize, uploads/downloads)
- `F22.8d` (Login URL & device-code card)
- `F22.9a` (Meetings disabled cleanly)
- `F22.10a`–`F22.10f` (New folder & Git clone)

## Exit Gate
- [ ] Full browser workflow (create/clone project → start agent → watch/type in terminal → queue/chat/ask-me) works on desktop browser and 360 px mobile viewport.
- [ ] All terminal, upload, and git-clone tests pass; Reviewer verdict: MERGE-READY.
