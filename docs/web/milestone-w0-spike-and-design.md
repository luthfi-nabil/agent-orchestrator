# Milestone W0 — Feasibility Spike & UI Mockups

- **Track:** Web Edition (separate from Desktop `M*`)
- **Goal:** De-risk every Linux, Docker, PTY, provider-login, sandboxing, and type-export assumption before writing production code, and produce HTML mockups for all new web/mobile screens for user approval.
- **Prerequisites:** User go-ahead on [`README.md`](./README.md) and [`../plan-web.md`](../plan-web.md).
- **User Review Gate:** `W1` does **not** begin until the user reviews `W0` mockups and spike results.

## Scope & Tasks

### `W0-D01` — Web & Mobile UI Mockups (Designer)
Produce static HTML mockups in `app/design/` reusing existing `styles.css` tokens (`--sp-*`, `--ts-*`, palette):
1. `web-login.html` — Single-user password + optional TOTP login screen, lockout/error state.
2. `server-settings.html` — Network mode (Way A1/A2), session timeouts, TOTP setup & recovery codes, projects root.
3. `chatbots.html` — Telegram & Discord switches, write-only token fields, allowlist IDs, default floor, done-report forwarding toggle (default on), explicit note that approvals are answered in the web UI only, and privacy notice.
4. `provider-login.html` — Embedded login terminal with prominent clickable URL + Copy button and large device-code banner (worked example: OpenCode / OpenCode Go).
5. `web-new-project.html` — Tab bar `+` menu (`Open folder`, `New empty folder`, `Clone repository`), clone progress view, and SSH deploy-key card (public key, fingerprint, copy, rotate, single-repo warning).
6. `web-mobile.html` — 360 px responsive layouts for Floor (list → detail), Chat, and Ask me (zero horizontal scroll).
7. `states.html` update — Add `disconnected / reconnecting` banner state.

### `W0-B01` — Linux, Docker, & Provider Feasibility Spike (Backend Developer)
Write findings with `[V]` verified evidence in `app/docs/web/spike-web.md`:
1. **Linux workspace build:** Build `am-core`, `am-term`, and `am-engine --no-default-features` inside `rust:1-bookworm`; catalog every Windows-only compile error.
2. **Linux PTY & process groups:** Verify `setsid` + `PR_SET_PDEATHSIG` + `killpg` under `tini` leaves zero orphan processes on stop or `kill -9`.
3. **Two-user container launch:** Verify `amserver` (uid 10001) spawning `amagent` (uid 10002) via `setpriv --reuid=10002 --regid=10002 --clear-groups` with only `CAP_SETUID`/`CAP_SETGID` cannot read `amserver` mode `0600` files.
4. **Headless provider logins in Docker:** Test login flow, credential storage path on `am-home` volume, and persistence across container recreate — starting with **`opencode-go` / `opencode`** (verify version pin, `opencode --standalone auth list`, `opencode-go` quota meter on Linux, and non-Anthropic backends like GitHub Copilot), followed by `claude`, `codex`, `gemini`, `antigravity`, `cursor`.
5. **TypeScript codegen check:** Prototype `ts-rs` on `EngineCommand` and `EngineEvent` to identify any non-serializable fields/handles that need view twins.
6. **Chatbot crate selection:** Evaluate lightweight Rust crates for Telegram long polling (`reqwest` raw vs wrapper) and Discord gateway (`tokio-tungstenite` vs `twilight-gateway`).
7. **Git clone & deploy key check:** Verify `git clone` as `amagent` with `GIT_SSH_COMMAND` deploy key and with `GIT_TERMINAL_PROMPT=0` + `GIT_ASKPASS=/bin/false` fails fast on missing HTTPS creds without leaking secrets.
8. **Optional gVisor (`runsc`) check:** Confirm whether PTYs and `git` work under `runsc` (document result; non-blocking).

## Acceptance Criteria Covered
- De-risks `F22.1`, `F22.2`, `F22.3`, `F22.5`, `F22.6`, `F22.7b`, `F22.8a`, `F22.10`.

## Exit Gate
- [ ] `app/docs/web/spike-web.md` committed/saved with concrete answers to items 1–8.
- [ ] All 6 new mockups + `states.html` update present in `app/design/`.
- [ ] User approves mockups and any scope adjustments from the spike before `W1` starts.
