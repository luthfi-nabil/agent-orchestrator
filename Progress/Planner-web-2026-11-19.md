# Planner (web version research), 2026-11-19

Temp job: research and plan Feature 22 (web server front end with chatbot gateway). Plan only, no code, CLAUDE.md not edited, nothing committed.

## Done
- Read CLAUDE.md, architecture.md, plan.md, plan-m7.md, plan-m8.md, research-subscriptions.md, every Cargo.toml, the mockup list and shared styles, plus api.rs, am-term session.rs, engine_backend.rs, secrets.rs, provider.rs for facts.
- Web search (2026-11-19) on headless login and server-use terms for Claude Code, Codex, Gemini CLI, Antigravity, Cursor and OpenCode. Results labelled [W]/[U] in the plan.
- Wrote `app\docs\plan-web.md`: crates (am-wire, am-server, am-chatbot, app\web), wire protocol, the shared engine `host` module, a snapshot-based browser terminal (reuses the two watch slots of watch_terminal_extra), TS types via ts-rs, mockup reuse, chatbots (Telegram long poll / Discord gateway, allowlist, Feature 17 posts, Feature 10 webhook mode for Telegram), auth and TLS, container hardening (two users, read-only root, caps dropped, no Docker socket), per-provider headless login and terms table, am-media off on the server, milestone 14 with 18 tasks M14-*, criteria F22.0a to F22.9a, risks, 12 open questions, proposed CLAUDE.md text (section 13, not applied).

## Findings to note
- api.rs types do not derive Serialize: a `wire` feature is needed.
- Terminal watching and log/fleet reads live in am-app's engine_backend.rs, not the engine: they must move to a shared host module first.
- keyring is windows-native only; Job Object, cmd shims and single instance are Windows only: a Linux port task comes first.
- Anthropic's terms (Feb 2026) limit subscription OAuth tokens to Claude.ai and Claude Code; running the official CLI on a server unattended is not confirmed either way: user check before go-live (Q1).

## Next
- The user reviews plan-web.md and answers section 14. After approval: Designer M14-D01 and Backend spike M14-B00.
