# Web-based agent orchestrator: execution plan (Feature 22, milestone 14)

Written by the Orchestrator (lead), 2026-11-19. Status: **PLAN ONLY, waiting for the user's approval.** No code started, `CLAUDE.md` unchanged.
Full design and acceptance criteria: `app\docs\plan-web.md` (revision 2). Linux findings: `app\docs\spike-linux.md`. This file is the short version for running the work.

## 1. Goal

A second front end for the same Rust engine: a web UI plus Telegram and Discord chatbots, running on a Linux home server or in Docker. The Windows Iced desktop app stays the main product. The server is a separate instance (no shared floor, no remote client).

## 2. Decisions from the user (2026-11-19)

| Topic | Decision |
|---|---|
| Users | One user, private home box, no GPU, reached over the private network (Tailscale default, or LAN with a local CA) |
| Chatbots | Telegram and Discord; either, both or none; done reports go to the bots (switch per bot, default on) |
| Approvals | Bots never show or answer approvals and nothing is auto-granted. Approvals are answered in the web UI. (Reading of "skip all approvals": still to confirm, Q14) |
| Providers | All must run on the server. OpenCode is the priority provider |
| Meetings, voice, speech | Off on the server (`am-media` not built) |
| Egress allowlist | Off |
| Terminal | Snapshot renderer first, xterm.js later |
| Projects | Open a new empty folder or clone a repository from the UI; desktop and server copies are separate and kept apart through git |
| Rules kept | Subscription CLIs only, no API keys (Feature 13); never commit |

## 3. Architecture in short

- **New crates:** `am-wire` (serde + ts-rs types, frames), `am-server` (axum REST + `/ws`, argon2 login, optional TOTP, CSRF and Origin checks), `am-chatbot` (Telegram long poll, Discord gateway, allowlist, posts into the Feature 17 chat).
- **Shared engine:** `am-core`, `am-engine`, `am-term` unchanged in role. The UI-free half of `am-app\src\engine_backend.rs` moves into `am_engine::host` so both front ends use it.
- **Web UI:** TypeScript (Vite + Preact) in `app\web\`, styles from `design\styles.css`, types generated from the Rust types.
- **Browser terminal:** per-connection PTY snapshots (full frame plus row diffs, 20 fps cap), same main/extra slots as `watch_terminal_extra`.
- **Container:** non-root, two users, read-only root, `cap_drop ALL`, no Docker socket, memory and process limits, optional gVisor. Needed because skip-permissions is on by default.

## 4. Provider order for the first server release

1. OpenCode + GitHub Copilot (device login works headless; needs a paid Copilot plan)
2. Codex
3. OpenCode + ChatGPT Plus/Pro (headless login unproven)
4. Claude Code (only after the user has read Anthropic's terms, Q1)
5. Gemini, 6. Cursor, 7. Antigravity, 8. local models (CPU only, slow), 9. custom

Notes:
- OpenCode no longer offers an Anthropic login, so it must not be used with a Claude subscription.
- Antigravity login inside OpenCode is not recommended (ban reports; Google's FAQ warns against third-party tools). Official `agy` run directly is unverified. An AI Studio or Vertex API key would break Feature 13 and needs an explicit user decision.
- OpenCode Zen and Go use API keys, so they are excluded.

## 5. Phases (19 tasks)

| Part | Content | Owners | Gate to start |
|---|---|---|---|
| Pre | M14-D01 mockups (login, server settings, chatbots, provider login, mobile, new project); M14-B00 spike in Docker | Designer, Backend | User approves the plan |
| 14a | Linux port (process groups, file secret store, lock file, PTY login flow), `am_engine::host`, `am-wire`, desktop regression | Backend, Tester | No other work changing `engine_backend.rs`; board work retested |
| 14b | `am-server` (auth, sessions, `/ws`), web scaffold with read-only floor, agents, log, board | Backend, Frontend | 14a done |
| 14c | Terminal pump, uploads, new folder and clone, full control UI, phone layouts | Backend, Frontend | 14b done |
| 14d | `am-chatbot` for Telegram and Discord, Chatbots screen | Backend, Frontend | 14c done |
| 14e | `deploy\` (Dockerfile, compose, installer), per-provider Linux pass in the order above, tests, manual run on the home box, security review, `docs\run-server.md` | Backend, Tester, Reviewer, Documentation | 14d done |

Each part ends with test, review and a Progress note. The Designer's mockups and the spike touch no product code and can run beside other work.

## 6. Known Linux work (from the spike)

About 27 hours in total:
- `keyring` has no Linux backend: secret writes are lost. Fix: an encrypted 0600 file store (about 6 h).
- Process-tree kill does nothing on Linux. Fix: process group SIGTERM/SIGKILL, cgroup optional (about 4 h).
- Provider login needs a PTY flow (about 8 h); `single_instance` has no lock off Windows (about 1 h).
- Build is clean: 0 compile errors. Tests: 658 pass, 11 fail (fixtures: Windows paths, case, a screen-dependent `sh -i` test).
- Not yet run on Linux: `am-media` (off on the server), `am-app`, the real provider CLIs.

## 7. Risks

- **Provider terms.** Running subscription CLIs unattended on a server may break a provider's terms; the user has not read them yet. Nothing goes live until the user says yes (go-live gate).
- **Skip-permissions on a network server.** Mitigated by container hardening, private-network access only and login with TOTP.
- **Copilot is paid.** The first backend needs a paid plan; the user must say which subscriptions they have (Q15).
- **Touching `engine_backend.rs`.** It is shared with the desktop and the meeting work, so 14a waits for a quiet moment.
- **Machine limits.** About 3 GB free RAM during builds (use `-j 1` or `-j 2`); disk was full once on 2026-11-19, build folders now follow the `CLAUDE.md` rule.

## 8. Open questions for the user

1. Q1: have you read each provider's terms for server use? (go-live gate)
2. Q13: Tailscale (default) or LAN with a local certificate authority?
3. Q14: does "skip all approvals" mean the bots never show or answer approvals and nothing is auto-approved?
4. Q15: which subscriptions do you have (Copilot is needed for the first backend; ChatGPT, Claude optional)?
5. Q16: M14 before or after the meeting milestone 11 (default: after)?

## 9. How the Orchestrator will run it

- After approval: apply the Feature 22 text (plan-web.md section 13) to `CLAUDE.md`, then start the Designer (M14-D01) and the Backend spike (M14-B00) together.
- One temp per task, Claude Sonnet 5.5 for Backend, Frontend and Tester, Opus 5.5 for Planner and Designer; Reviewer on Gemini 4 Argon (High) with Opus 5.5 as fallback; Documentation on Copilot Gemini 4 Hydrogen with Haiku 5.5 as fallback. Check usage before every dispatch (90% rule).
- Build folders: only `app\target` or one `app\target-<purpose>` per job, deleted when the job ends.
- Progress files go to `Progress\`, one per agent per day.
