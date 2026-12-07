# Test report: M20 web app (M20-T1)

Date: 2026-11-26. Tester: M20 Tester (temp). Build folder: `app\target-m20-test` (deleted after the run). PATH had `C:\msys64\mingw64\bin` first.

## Verdict
**PASS for AC-1..AC-12, AC-13 PASS for build, runtime health, persistence and SIGTERM (provider CLIs in Linux PTYs and the in-browser `/ws/login` flow not run).** Two failures in `am-engine` are old and documented, not caused by M20.

## Results by step
| # | Step | Result |
|---|---|---|
| 1 | `web-app`: `cargo test` (embedded `frontend/dist` built just before) | PASS: 18 unit, 10 REST (`tests/api.rs`), 5 WS incl. `terminal_streams_replays_resizes_and_reattaches` and `control_socket_hydrates_and_relays_commands_and_events` (`tests/ws.rs`) |
| 1b | `GET /` serves the built `index.html`, not the placeholder | PASS (live smoke: `<title>Agent Monitor</title>`, `/assets/index-Bgbbnwls.js`). Note: this was a debug build, where rust-embed reads the folder from disk; a release or Docker build embeds it (Docker image served the same page) |
| 2 | `am-term` tests | PASS 17/17 (`replay_then_live_without_gap_or_duplicate`, `subscribe_output_replays_and_streams_raw_bytes`, slow-subscriber prune, ring cap) |
| 3 | `am-core` tests (incl. `AM_DATA_DIR`, `appstate.rs`) | PASS 258 unit + integration, 0 failed |
| 4 | `am-engine --no-default-features` | lib 284 PASS; `serde_api` 3/3 PASS; `secrets_file` 2/2 PASS. With `--no-fail-fast` every integration suite passes except 2 old failures (below) |
| 5 | `cargo check -p am-app` | PASS (1 warning). `am-app` has no lib target, so `cargo test -p am-app --bins`: 382 PASS, 0 failed |
| 6 | Linux: `cargo check --manifest-path web-app/Cargo.toml --target x86_64-unknown-linux-gnu` | PASS |
| 7 | Frontend: `npx tsc --noEmit` and `npm run build` | PASS (2437 modules, built in 0.4 s) |
| 8 | Live smoke (`--port 18765 --token ... AM_DATA_DIR=temp`) | PASS: `/api/health` 200; unauth `/api/bootstrap` 401; bad login 401; good login 200 with `am_session=...; HttpOnly; SameSite=Lax; Path=/`; authed `/api/bootstrap` 200 JSON; `/` 200 HTML; process killed, no leftover, `app.json` + `logs` in the data dir |
| 9 | Docker (daemon running): `docker compose build` | PASS (multi-stage image `agent-monitor-web:latest`). Run: health 200, unauth bootstrap 401, `/` serves the SPA, `app.json`+`logs` written to the `/data` volume, `docker stop` exits 0 within 1 s (clean SIGTERM) |

## Known failures (pre-existing, not M20)
- `am-engine --test guardrails_extra f8_4_agy_model_groups_and_stale_reading`: timeout. Documented in `test-report-m14-m16-m17.md` and `Tester-2026-11-19.md`.
- `am-engine --test provider_wiring f15_6_claude_add_dir_dialog_is_answered_on_screen_and_logged`: timeout. Documented in `test-report-m15.md`.

## Per acceptance criterion
| AC | Result | Evidence |
|---|---|---|
| AC-1 standalone binary, no Iced/media | PASS | `web-app` depends on `am-engine` with `default-features = false`; builds, tests and Linux check pass; binary starts and runs floors |
| AC-2 LAN access and auth | PASS (automated) | 401 without a session (REST and WS), HttpOnly cookie on login, `upgrade_needs_a_session_and_a_matching_origin`, `cross_origin_writes_are_refused`, `login_is_rate_limited`. `--lan` binding (0.0.0.0) was seen in the Docker banner (LAN URL printed); not tried from a second device |
| AC-3 hydration and multi-client sync | PASS (automated) | `control_socket_hydrates_and_relays_commands_and_events`, `floors_open_bootstrap_command_close`. Visual check in two browsers not done |
| AC-4 terminal and replay | PASS (server side) | `terminal_streams_replays_resizes_and_reattaches`, am-term replay and live fan-out tests. xterm rendering not checked in a browser |
| AC-5 dynamic resize | PASS (server side) | resize covered in the WS terminal test; am-engine screen detection suites pass |
| AC-6 tabs and folder browser | PASS (API) | `browse_stays_inside_the_root`, `lists_folders_only_and_marks_git`, open/close in `floors_open_bootstrap_command_close`. UI badges not checked |
| AC-7 agent lifecycle | PASS (engine) | engine suites `agent_remove`, `clear_flow`, `floors` pass; restart persistence seen via `app.json`. UI buttons not clicked |
| AC-8 composer, uploads, queue | PASS (API/engine) | `upload_limits_and_download_guard`, `download_is_limited_to_attachment_folders`, `composer_flow`, queue unit tests |
| AC-9 chat, board, Ask Me | PASS (engine) | `chat_flow`, `board_flow`, `board_extra` pass. UI not clicked |
| AC-10 inspection and guardrails | PASS (engine) | `activity_flow`, `guardrails`, limits and event-log tests pass, apart from the old `f8_4` failure above |
| AC-11 providers and automations | PASS (API/engine) | `settings_round_trip`, `serde_api` (secret never shown by Debug, only webhook reveal writes a secret), `automations_commands`, `secrets_file` |
| AC-12 desktop zero regression | PASS | am-core, am-term, am-engine, am-app all pass except the 2 old failures above |
| AC-13 Docker, Linux runtime, persistence | PARTIAL PASS | Image builds; `/api/health` 200; data volume holds `app.json`; SIGTERM clean (exit 0). Not run: restart of the container with the same volume then re-read of secrets and CLI logins, provider CLIs in Linux PTYs, in-browser `/ws/login` with a real CLI (only the "known providers only" refusal is unit-tested) |

## Not covered (needs a person or a browser)
Browser interaction with the React UI (no Playwright session run), second LAN device, real provider CLIs inside the container, container restart with volume reuse.

Cleanup: `app\target-m20-test` deleted. Docker image `agent-monitor-web:latest` was left in place (rebuildable); test container and volume removed.
