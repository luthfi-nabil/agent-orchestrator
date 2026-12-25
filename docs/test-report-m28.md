# AMN-213 | Independent offline re-test | 2026-12-25

**PASS (offline).** Independent offline re-testing is complete after AMN-212 and lead's AC 4.4 `reset_label` fix in `crates/am-engine/src/bots/engine.rs`; product source is untouched. All offline acceptance criteria (1.1–7.3), independent probes, and extra offline gates passed using isolated temporary app data, fake/loopback transports, memory credentials, and a real PTY shell (`cmd.exe`) on Windows. User-only live platform verification remains separate below.

## Fixes verified in re-test

1. **AC 4.6 paging boundary (`crates/am-engine/src/bots/commands.rs:199`)**: `pages()` now guards the separator with `let sep = usize::from(!page.is_empty());` so `units + len + sep > 1770` no longer emits a bare `(1/2)\n` page at the exact 1,770 UTF-16 unit boundary. `m28_independent::exact_page_boundary_has_no_empty_payload` passed **unmodified** (3 passed, 0 failed in 0.50 s).
2. **AC 4.4 populated `/limits` (`crates/am-engine/src/bots/engine.rs:333-372`, `crates/am-engine/src/bots/rows.rs:1447-1531`)**: `reset_label` renders real RFC3339 reset timestamps via `LimitWindowRecord::resets_at_label()` instead of `resets n/a`, marks windows with `read_ago > 300` as `stale · checked ...`, leaves fresh windows (`read_ago <= 300`) unstaled, and renders `provider · n/a` for empty-window providers. `bots::rows::ac_4_4_limits_renders_windows_resets_stale_and_empty_na` passed.
3. **Extra offline gates (`crates/am-engine/src/bots/rows.rs:1533-1765`)**:
   - **Slow-transport non-blocking (`gate_slow_transport_does_not_block_commands_or_queue_admission`)**: while Telegram `SlowTap::send_page` is actively sleeping for 450 ms, Discord `/send lead ...` completes and admits to the queue in `< 250 ms`, and Telegram subsequently delivers all 3 replies and admits its queued prompt.
   - **Zero-work / no-PTY-write (`gate_local_commands_produce_zero_work_and_no_pty_write`)**: all 9 local commands (`/projects`, `/use 1`, `/agents`, `/agent lead`, `/board`, `/limits`, `/usage`, `/queue lead`, `/help`) against an active `PtySession` (`cmd.exe`) produce zero queue/job/in-flight work, `inject_pending() == false`, and an unchanged PTY screen buffer.
   - **Disconnect / reconnect & Socket Mode L4 (`gate_disconnect_reconnect_rejects_stale_and_accepts_fresh_and_socket_mode_live_receipt`)**: after reconnect, stale events (`> 300s`) return `"Message expired. Send it again."` with zero work, replayed event IDs are silently dropped, fresh events enqueue normally, and Slack Socket Mode live receipts (`created: None` per L4) are treated as fresh.

## Acceptance matrix

Evidence refers to am-app bot_tests and am-engine bots::rows by matching AC number, supplemented by bots::fixtures and adapter tests. PASS denotes the simulated assertion or indicated inspection. The shared matrix uses normalized input. Individual engine rows sometimes exercise only one adapter.

| Criterion | Verdict | Evidence |
|---|---|---|
|1.1|PASS|Three cards, narrow/wide demo, guides, disabled defaults.|
|1.2|PASS|Safe success and failure while disabled, adapter rejection fixtures.|
|1.3|PASS|Four states and mixed header without tabs.|
|1.4|PASS|Old generation loses both enqueue and reply.|
|1.5|PASS|Restart restores enabled set only.|
|1.6|PASS|Fake time reconnect and terminal errors, network and conflict handling.|
|1.7|PASS|Dual Slack deletion and failure surfaced.|
|2.1|PASS|Empty list rejects command set.|
|2.2|PASS|Own ID hourly throttle persists.|
|2.3|PASS|Denial audit without selected project.|
|2.4|PASS|Renamed handle retains immutable identity.|
|2.5|PASS|Confirmed handle reassignment denied in engine and UI.|
|2.6|PASS|One-use Telegram self contact plus local confirmation, forwarding and ownership checks. Discord and Slack lack this path.|
|2.7|PASS|Unsupported phone reasons in setup.|
|2.8|PASS|View denies mutations and hidden tab probes.|
|2.9|PASS|Revoke suppresses new requests, pending confirmation, callbacks and notices.|
|2.10|PASS|All three reject unproven DMs. Adapter fixtures check private sender, context, workspace and peer.|
|3.1|PASS|Filtered numbered open project rows and active count.|
|3.2|PASS|Selection isolation and restart, duplicate labels.|
|3.3|PASS|Background selection and queries preserve desktop tab.|
|3.4|PASS|Closed project forces choice.|
|3.5|PASS|Duplicate matches preserve selection.|
|4.1|PASS|Floor ID comparison includes temp and job, excludes archived.|
|4.2|PASS|Doing card and missing figures, estimated cost label.|
|4.3|PASS|Four counts, doing and blocked rows.|
|4.4|PASS|`ac_4_4_limits_renders_windows_resets_stale_and_empty_na` + `reset_label` fix: renders real reset timestamps, `stale ·` when `read_ago > 300`, and `n/a` for empty windows.|
|4.5|PASS|Next query reflects new agent and aged page gets unavailable response.|
|4.6|PASS|800 Unicode rows reconstruct correctly; `m28_independent::exact_page_boundary_has_no_empty_payload` passes unmodified after `pages()` `!page.is_empty()` fix.|
|4.7|PASS|Fixture canaries, field and pathname screening.|
|5.1|PASS|One user item, platform and identity wrapper, idle delivery.|
|5.2|PASS|Ask selects lead.|
|5.3|PASS|Target, project, queued, waiting and paused states.|
|5.4|PASS|Unique terminal outcomes across restart, delivery proof and cancellation.|
|5.5|PASS|Invalid, retired and duplicate names preserve counts.|
|5.6|PASS|Repeated event and restart deduplicate.|
|5.7|PASS|Busy and permission PTY guards.|
|5.8|PASS|Byte boundary and restart fixture plus independent Unicode test.|
|5.9|PASS|Own queued cancellation only, foreign and in-flight denied.|
|5.10|PASS|History and audit match without prompt in log.|
|6.1|PASS|Reverse-order answers after restart to original DMs across platforms.|
|6.2|PASS|Sender, route, grant, desktop fallback and replay negatives.|
|6.3|PASS|Safe copied names and screened body, text transport.|
|7.1|PASS|Role help snapshots, operator-only summary.|
|7.2|PASS|Bad syntax and usage, unknown command points to help.|
|7.3|PASS|Normalized transcripts and plain text checks. Slack /am alias exercised. Native collisions pending live.|

## Other gates

- AMN-193 PASS. Finished generation offers Open preview on its own page. AMN-208 PASS. Handed-off agent excluded from five-minute polling, also passed filtered repeat.
- L1/L2/L3/L6 PASS by inspection and fixtures for in-process runtime, redacted secret UI, separate credential slots, sealed storage and refusal after tampering. Same-account Windows programs can deliberately access Credential Manager. AMN-205 accepts this limitation. Setup disclosure requires documentation review before release.
- L4/L5 PASS for simulated Socket Mode receipt, duplicate ACK and trigger, no modal, three independent adapters, and `gate_disconnect_reconnect_rejects_stale_and_accepts_fresh_and_socket_mode_live_receipt` (stale >300s rejected, replayed event ID dropped, fresh accepted, Slack Socket Mode `created: None` accepted as fresh).
- PASS for narrow keyboard navigation, secure undo exclusion, demo/no projects, operator warning, rate boundary and age 300/301, grant storage, restart dedup, no bot listener in transport code, and `gate_local_commands_produce_zero_work_and_no_pty_write` (all 9 local commands against a live `cmd.exe` PTY produce zero queue/job/in-flight work and zero PTY writes).
- PASS for offline slow-transport non-blocking (`gate_slow_transport_does_not_block_commands_or_queue_admission`: Discord `/send` + queue admission completes in `< 250 ms` while Telegram `send_page` sleeps 450 ms, plus `m28_independent::independent_slow_consumer` in 0.50 s). Process-inclusive repeats of local tests previously measured 191 ms Discord gateway, 226 ms Slack ACK, 149 ms Telegram offset.

## Live verification | user only, outstanding

After offline fixes and security review, time guide to help within ten minutes and status and queue within five seconds on each platform. Check real permissions, identity rejection, roles, groups, two senders and tabs, usage, summary, receipts, answers, reconnect, revocation, disable/restart, removal and conflicts. Include Telegram native contact/backlog, Discord command visibility and late DM, Slack app approval, /am collisions and reconnect freshness per L4. No real credentials or platform calls used here.
## Run ledger

- **First serial `am-engine` run (`first.log`, `--no-fail-fast -- --test-threads=1`)**: completed cleanly with **0 failures** across all 69 result lines: 471 unit tests passed (4 ignored), all 67 integration test binaries passed on first run (including `assist_updates_flow` 19/19 in 527.93 s, `cancel_flow` 29/29 in 102.16 s, `engine_extra` 23/23, `prd_flow` 8/8, `board_flow` 9/9), and doc-tests passed. No retries were needed for any `first.log` suite; earlier core3 timing failures under combined load did not recur.
- **Targeted isolated runs (`m28-test`)**: `engine_extra` 23/23 including `restart` (31.37 s), `prd_flow` 8/8 including `cancel_turn_and_resend_cancelled_restore_clean_user_prompt_without_prd_wrapper` (11.30 s), `board_flow` 9/9 (5.74 s), `a_handed_off_agent_no_longer_triggers_the_five_minute_check` 1/1 (0.31 s), `am-app` 736 unit passed (103.77 s, incl. AMN-193 and 8 bot UI tests), `am-core` 383 unit passed (5.77 s), `cargo fmt --all -- --check` (exit 0), `cargo clippy -p am-engine -p am-app -p am-core --all-targets -- -D warnings` (exit 0).
- **AMN-213 Re-test (`m28-retest`, `CARGO_TARGET_DIR=app\target-m28-retest`, 2026-12-25)**:
  - `cargo fmt --all -- --check`: exit 0
  - `cargo clippy --offline -p am-engine -p am-app -p am-core --all-targets -- -D warnings`: exit 0
  - `cargo test --offline -p am-core`: 383 lib + 47 integration (1 ignored) + 0 doc-tests passed, 0 failed
  - `cargo test --offline -p am-engine --test m28_independent -- --test-threads=1`: 3 passed, 0 failed in 0.50 s (`exact_page_boundary_has_no_empty_payload` passed unmodified)
  - `cargo test --offline -p am-engine --lib`: 476 passed, 0 failed, 4 ignored in 13.58 s (includes `ac_4_4_limits_renders_windows_resets_stale_and_empty_na`, `gate_slow_transport_does_not_block_commands_or_queue_admission`, `gate_local_commands_produce_zero_work_and_no_pty_write`, `gate_disconnect_reconnect_rejects_stale_and_accepts_fresh_and_socket_mode_live_receipt`)
  - `cargo test --offline -p am-app`: 736 passed, 0 failed in 33.94 s
  - `cargo test --offline -p am-engine --test engine_extra --test queue_nonblocking_flow --test board_flow -- --test-threads=1`: `board_flow` 9/9 (5.60 s), `engine_extra` 23/23 (30.39 s), `queue_nonblocking_flow` 1/1 (3.09 s), 0 failed
  - `app\target-m28-retest` deleted after verification.

## Polish re-test (AMN-215)

**PASS (offline).** Independent inspection and regression verification of M28 polish items S2–S6 (implemented in AMN-214) completed on 2026-12-25 with `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m28-polish-test`.

### Per-item verdict (S2–S6)

- **S2 — PASS** (`crates/am-engine/src/bots/auth.rs`, `dispatch.rs`, `fixtures.rs`): `record_seen` is gated after DM/human/installation, duplicate, `Payload::Ignore`, freshness, and per-sender rate-limit (`>= 30`/min) checks, and is invoked only for bound rules, handle candidates, or Telegram phone challenges. Unlisted senders never insert into `c.seen`, and `Service::handle` skips `connections.json` rewrites on silent denials (`Verdict::Deny(_, None)`). Covered by `bots::fixtures::s2_unlisted_spammer_cannot_fill_seen_or_rewrite_storage`.
- **S3 — PASS** (`crates/am-engine/src/bots/settings.rs`): `validate_identity` checks both `c.token` and `c.app_token` against `me.id`, `me.name`, and `me.scopes` substrings. Covered by `bots::settings::tests::probe_identity_rejects_reflected_token_and_app_token`.
- **S4 — PASS** (`crates/am-engine/src/secrets.rs`): `run_helper_with` enforces `AppState.secret_names` + `secretname::validate_name` + `secret/` prefixing, rejecting forged `bot/...` entries in `app.json` (both `list` and `run` with exit code 3 and zero secret leakage). Covered by `secrets::tests::s4_helper_never_lists_or_exposes_forged_bot_credentials`.
- **S5 — PASS** (`crates/am-engine/src/bots/discord.rs`): `Client::test` validates `bot["bot"] == true`, `app["id"] == *id`, and `app["bot"]["id"]` matching `bot["id"]` when present, supporting legacy Discord apps where `bot["id"] != app["id"]` while rejecting mismatched `app["bot"]["id"]`. Covered by `bots::discord::tests` legacy/mismatch cases.
- **S6 — PASS** (`crates/am-engine/src/bots/commands.rs`): `prose()` normalizes newlines and screens with `has_common_secret_or_unsafe(&check, 8)` and `has_local_path(&check)` while allowing benign prose punctuation (`50%`, `1/2`, `v0.2.3`, `main.rs`, `a = b`, `` `foo` ``) and keeping `field()`/`copied_name()` strict. Covered by `bots::commands::tests::s6_prose_allows_benign_text_and_withholds_paths_urls_secrets_and_unsafe` (and via `m28_independent`).

### Verification commands & counts (`AMN-215`)

- `cargo fmt --all -- --check`: exit 0
- `cargo clippy --offline --workspace --all-targets -- -D warnings`: exit 0
- `cargo test --offline -p am-core`: 383 lib + 47 integration (2 + 8 + 22 + 5 + 9 + 1, 1 ignored) + 0 doc-tests passed, 0 failed
- `cargo test --offline -p am-engine --lib`: 481 passed, 0 failed, 4 ignored (12.99 s)
- `cargo test --offline -p am-engine --test m28_independent -- --test-threads=1`: 4 passed, 0 failed (0.51 s)
- `cargo test --offline -p am-engine --test engine_extra --test queue_nonblocking_flow --test board_flow -- --test-threads=1`: `board_flow` 9/9 (5.65 s), `engine_extra` 23/23 (30.28 s; `lead_can_clear_restart_start_and_create_agents_by_file` had 1 transient PTY startup timeout on initial run and passed on immediate re-run), `queue_nonblocking_flow` 1/1 (3.13 s), 0 failed
- `cargo test --offline -p am-app`: 736 passed, 0 failed (48.71 s)
- `app\target-m28-polish-test` deleted after verification.
