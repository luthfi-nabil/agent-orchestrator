# AgentMonitor Web Edition — Starter Milestones

> **Separate from Desktop Milestones (`M1`–`M17`).**
> Desktop milestones continue on `M*` in `app/docs/plan-m*.md`. Web Edition milestones use `W0`–`W5` in `app/docs/web/` so planning, tracking, and dispatch stay cleanly separated.

## Background & Reference Spec
- Full technical design, user decisions (`D1`–`D19`), wire protocol, security model, and `F22.*` acceptance criteria live in [`../plan-web.md`](../plan-web.md).
- **Core architectural rule:** The Windows Iced desktop app (`am-app`) remains the primary product. The Web Edition is a **second front end** sharing `am-core`, `am-term`, and `am-engine` (built with `--no-default-features`, excluding `media`/Whisper).
- **Updated baseline (post-M14/M15/M16/M17):** Since `plan-web.md` was drafted (when it tentatively used `M14` for web), desktop milestones `M14`–`M17` have landed:
  - `opencode` and `opencode-go` are now separate providers (`model_args: "mini --model $models"`, `skip_env` with `OPENCODE_CONFIG_CONTENT={"permission":"allow"}`, per-provider `cli_env`), and `opencode-go` has a working quota meter.
  - Prompt history persistence, queue Copy button, non-blocking failed queue (`queueContinueOnFailure`), and combined tab bar notifications are part of the desktop feature set and should be carried into the web UI in `W3`.

## Starter Milestone Roadmap

| Milestone | File | Focus | Key Deliverables | Depends On |
|---|---|---|---|---|
| **W0** | [milestone-w0-spike-and-design.md](./milestone-w0-spike-and-design.md) | Feasibility Spike & UI Mockups | `spike-web.md` (Linux Docker build, PTYs, headless logins, `setpriv`, `ts-rs`, `git clone`) + Web/Mobile HTML mockups | User approval of plan |
| **W1** | [milestone-w1-linux-and-host.md](./milestone-w1-linux-and-host.md) | Linux Engine Port, Shared `host`, & `am-wire` | Linux `am-term`/`am-engine` + `FileSecretStore`, `am_engine::host` extraction, `am-wire` crate + TS codegen golden test, desktop regression pass | W0 |
| **W2** | [milestone-w2-server-auth-and-readonly-ui.md](./milestone-w2-server-auth-and-readonly-ui.md) | `am-server`, Auth/Sessions, & Read-Only Web UI | `am-server` (axum, argon2id, TOTP, CSRF, Origin, TLS/Way A, `/ws` + `hello`/`ev`/`resync`), `app/web/` scaffold (Vite + Preact + TS), login & read-only floor/board/log | W1 (+ W0 mockups) |
| **W3** | [milestone-w3-terminal-control-and-projects.md](./milestone-w3-terminal-control-and-projects.md) | Live Terminal, Full Control, & Project Management | 20 fps snapshot/diff terminal pump + `<canvas>` UI, composer/uploads, Queue/Chat/Ask me/Providers/Guardrails/Automations, New Folder & Git Clone (deploy key), 360px mobile layout | W2 |
| **W4** | [milestone-w4-chatbot-gateway.md](./milestone-w4-chatbot-gateway.md) | Chatbot Gateway (Telegram & Discord) | `am-chatbot` crate (outbound polling/gateway, allowlists, Feature 17 inbox sync, Ask me buttons, done-report forwarding, web-only approvals) + Chatbots UI | W3 |
| **W5** | [milestone-w5-container-hardening-and-providers.md](./milestone-w5-container-hardening-and-providers.md) | Docker Hardening, Provider Pass, & Go-Live | `deploy/` (Dockerfile, `install-clis.sh`, `compose.yaml` Way A1/A2), two-user `amserver`/`amagent` sandbox, per-provider Linux pass, security review, `docs/run-server.md`, home-box E2E test | W4 |

## Non-Negotiable Guardrails (Every Milestone)
1. **Desktop safety (`F22.0a`, `F22.0b`):** Desktop `am-app` builds and passes its full test suite after every milestone; `am-app` never enables feature `wire` or links `axum`, `ts-rs`, or `am-chatbot`.
2. **Subscription CLIs only (`Feature 13`, `F22.7d`, `F22.8f`):** No API keys in server/agent environments; no Anthropic subscription login inside OpenCode.
3. **User review gate:** No production code starts in `W1` until `W0` mockups and spike findings are reviewed and approved by the user.
4. **No meetings/voice on server (`D13`, `F22.9a`):** Server builds without `media` (no GPU, no Whisper, no mic button).
5. **Single-user private home server (`D1`, `D10`):** Reached over private network (Way A: Tailscale `A1` or LAN + local CA `A2`); no public unauthenticated exposure.

## Open Decisions to Confirm Before/During W0
Carried forward from `plan-web.md` Section 14 (none block starting `W0` spike/mockups, all have defaults):
- **Q1 (Go-live gate):** User reviews vendor Terms of Service for unattended server use before production go-live.
- **Q13 (Network):** Way A1 (Tailscale HTTPS, default) vs Way A2 (home LAN + local CA via `am-server check --make-cert`).
- **Q14 (Approvals):** Confirm "skip all approvals in bots" = mission/webhook approvals stay web-UI-only and are never auto-approved (default: yes).
- **Q15 (Priority provider on server):** Confirm whether `opencode-go` (now a first-class provider with working quota meter) or `opencode` + GitHub Copilot is the default server provider.
