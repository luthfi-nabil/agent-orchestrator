# Planner (web plan revision), 2026-11-19

Temp `planner-web-plan-revision`, claude / claude-opus-5-5. Job: revise `app\docs\plan-web.md` (Feature 22, milestone 14) with the user's answers of 2026-11-19. Plan only: no code, `CLAUDE.md` not edited, nothing committed.

## Done
- Section 0: answers D8-D19 recorded (home box with no GPU; way A; egress off; snapshot terminal; no meetings or voice on the server; bots do not handle approvals, never auto-granted; desktop and server as separate instances; no remote client; done reports to the bots by default; new folder and clone from the UI; OpenCode as the priority provider).
- New 4.7 (new folder and clone: name rules, URL rules, SSH deploy key or the user's git config, masking) and 4.8 (same project on desktop and server: separate floors, kept apart through git, how to move one).
- 5.1: done-report forwarding (default on) and approvals left out of the bots. 6.2: way A1 (Tailscale) and A2 (LAN with a local CA). 7.2: egress proxy removed.
- 8.3 and new 8.4: OpenCode backends with no API key. GitHub Copilot [W] works; ChatGPT Plus/Pro [W]/[U] depends on the headless flow; local models [W] are CPU only. Zen is out (API key) and Go is out [U]. The Anthropic login is gone from OpenCode [W].
- New 8.5: proposed provider order for the first release: OpenCode + Copilot, then Codex, OpenCode + ChatGPT, Claude Code, Gemini, Cursor, Antigravity, local, custom.
- Section 10: milestone order (no dependency on M10/M11; 14a waits until `engine_backend.rs` is quiet). The spike now has OpenCode and git items (8, 9). New task M14-B09 (clone). B06 now covers done-report forwarding and approvals. B07 and B08 install and test OpenCode first. Now 19 tasks.
- Criteria F22.5j, F22.8e, F22.8f and F22.10a-f added; F22.5d and F22.6d changed. New risks added. Proposed CLAUDE.md text updated. Open questions cut to Q1, Q13-Q16.

## Blocked
Drive D: was full (0 bytes free) on 2026-11-19. The revised plan and this note were first written to the scratchpad on C: and must be copied to `app\docs\plan-web.md` and `Progress\` once there is space.

## Still open
Q1 terms; Q13 Tailscale or LAN; Q14 approvals reading; Q15 which subscriptions; Q16 M14 before or after M11.
