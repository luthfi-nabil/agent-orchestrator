# Milestone W5 — Docker Hardening, Per-Provider Linux Pass, & Go-Live

- **Track:** Web Edition (separate from Desktop `M*`)
- **Goal:** Package `am-server` and `am-helper` in a hardened multi-stage Docker container with two-user privilege separation, verify every supported subscription CLI on Linux (starting with `opencode-go` / `opencode`), complete the security review, and deliver the operator runbook.
- **Prerequisites:** `W4` complete; user confirms vendor Terms of Service (`Q1`) before production go-live.

## Scope & Tasks

### `W5-B01` — Hardened Container & Deployment Assets (Backend Developer)
Create `app/deploy/`:
- `Dockerfile` (multi-stage):
  - Stage 1 (`rust:1-bookworm`): builds release `am-server` and `am-helper` (`am-engine --no-default-features`).
  - Stage 2 (`node:22`): builds `app/web/dist/` (embedded into `am-server`).
  - Stage 3 (`debian:bookworm-slim`): `tini`, `git`, `ca-certificates`, `bash`, `procps`, Node 22, and `install-clis.sh` (pinned versions, optional build args, OpenCode first).
- Two-user isolation (`amserver` uid 10001 / `amagent` uid 10002):
  - Server spawns agents via `setpriv --reuid=10002 --regid=10002 --clear-groups` so `amagent` cannot read `secrets.enc`, master key, `server.json`, or `sessions.json`.
- `compose.yaml` (Way A1 Tailscale loopback `127.0.0.1:8740:8740`, plus documented Way A2 LAN+TLS variant):
  - `user: 10001:10001`, `read_only: true`, `tmpfs: /tmp`, `cap_drop: [ALL]`, `cap_add: [SETUID, SETGID]`, `no-new-privileges:true`, `pids_limit: 1024`, `mem_limit: 8g`, `cpus: 4`.
  - Persistent volumes: `am-state` (`/var/lib/agentmonitor`, `amserver`), `am-home` (`/home/amagent`, `amagent`), `projects` (`/srv/projects`).
  - No Docker socket, no `privileged`, no host network, no egress proxy (`D11`).
- Optional sample `Caddyfile` (documented Way B option).
- Startup checks: refuse root, warn once on any API-key env vars (including `OPENCODE_API_KEY`) and strip them from agent envs.

### `W5-B02` — Per-Provider Linux Verification Pass (Backend Developer)
Verify in priority order inside the real container (`opencode-go` / `opencode` first, then `claude`, `codex`, `gemini`, `antigravity`, `cursor`):
- Headless login through the browser Login terminal; credentials persist on `am-home` across container recreate.
- Login check accuracy (e.g., `opencode --standalone auth list`; reject OpenCode API-key entries with `"API key login not allowed (Feature 13)"`; no Anthropic login in OpenCode).
- Brief delivery proof, idle/busy, and permission-prompt screen markers on Linux PTYs (Feature 15 re-verified on Linux).
- Usage-limit meters (`opencode-go` quota, etc.) and Claude Linux hooks path (`/usr/local/bin/am-helper`).
- Server default provider setting (does not alter desktop defaults).

### `W5-W01` — Operator & User Documentation (Documentation)
Write `app/docs/web/run-server.md`:
- Fresh Linux host → running container (`am-server passwd`, `compose up`, Way A1 Tailscale HTTPS & Way A2 local CA).
- Provider login walkthrough (`opencode-go` / `opencode` first, then others) + deploy key & git credential helper setup.
- Separate desktop vs server workflow (`D15`, git branches, manual floor copy warning).
- Volume backup/restore, image upgrades (`F22.8c`), chatbot setup, approvals rule, and privacy notice.

### `W5-T01` — Home-Box End-to-End & Container Security Test (Tester)
Manual + scripted E2E run on the user's Linux home box (or Docker host):
- `compose up`, login from a phone over Way A, log in `opencode-go` / `opencode` via browser Login terminal, run an orchestrator task end-to-end.
- Clone a repo with the SSH deploy key.
- Answer an Ask me question via Telegram button and Discord reply; confirm done report arrives; confirm mission/webhook approval is refused in bot and answered in web UI.
- Verify container hardening: `id` is non-root, write to `/` fails, `amagent` cannot read `secrets.enc` / `server.json` / `sessions.json`, image upgrade preserves all volumes.
- Final desktop regression pass (`F22.0a`).

### `W5-R01` — Final Security & Architecture Review (Reviewer)
- Full security sign-off on auth, TLS/Origin/CSRF, container isolation (`F22.7*`), API-key stripping, and git clone safety.

## Acceptance Criteria Covered
- `F22.7a`–`F22.7f` (Container hardening, non-root, two-user isolation, read-only root, no API keys, runbook)
- `F22.8a`–`F22.8f` (Per-provider Linux logins, persistence across recreate, markers, OpenCode priority & no-API-key enforcement)

## Exit Gate
- [ ] All `F22.0`–`F22.10` acceptance criteria verified PASS (or any unsupported provider explicitly documented with reason per `F22.8a`).
- [ ] Security review sign-off: MERGE-READY.
- [ ] User confirms vendor ToS (`Q1`) before enabling unattended production use.
