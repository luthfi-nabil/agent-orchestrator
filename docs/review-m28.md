# M28 Code & Security Review (PRD-2 / v0.2.3)

- **Card:** AMN-203
- **Reviewer:** `m28-review` (Independent Reviewer + Security Reviewer)
- **Date:** 2026-12-25
- **Verdict:** **MERGE-READY** (offline; user-only live platform verification remains separate per `plan-m28.md` §8 and `test-report-m28.md`)
- **Build/test gates:** Inherited green from AMN-202 and AMN-213 (`docs/test-report-m28.md` PASS offline; no cargo builds run here).

## Scope reviewed

- **Bot core & engine integration:** `crates/am-core/src/queue.rs`, `crates/am-engine/src/{lib.rs,engine.rs,floor.rs,queue.rs,runtime.rs,composer.rs,chat.rs}`, `crates/am-engine/src/bots/{api.rs,mod.rs,auth.rs,storage.rs,settings.rs,commands.rs,dispatch.rs,engine.rs,receipts.rs,service.rs,transport.rs,fixtures.rs,rows.rs}`, `crates/am-engine/tests/m28_independent.rs`.
- **Platform adapters:** `crates/am-engine/src/bots/{telegram.rs,discord.rs,slack.rs}`.
- **Connections UI & bridge wiring:** `crates/am-app/src/{bots.rs,fake_bots.rs,bridge.rs,engine_backend.rs,main.rs,shortcuts.rs}`, `crates/am-app/src/app/{state.rs,view.rs,bot_tests.rs}`, `crates/am-app/src/app/update/{nav.rs,shortcut.rs,tick.rs}`, `crates/am-app/src/screens/{bots.rs,bots/access.rs,bots/control.rs,eventlog.rs,queue.rs,welcome.rs}`, `crates/am-app/src/model/queue.rs`.
- **Small fixes & re-test fixes:** AMN-193 (`Open preview` in `screens/prd_ai.rs`, `app/update/prd_ai.rs`, `app/prd_tests.rs`, `prd_map/real_engine_tests.rs`, `docs/user/prd-generation.md`, `CHANGELOG.md`), AMN-208 (`is_limit_check_excluded` skipping `handed_off_to` in `limits.rs` / `limits_tests.rs`), AMN-212 (`pages()` separator guard, `reset_label` fix, extra offline gates).
- **Helper isolation & dependencies:** `crates/am-helper/src/main.rs`, `crates/am-engine/src/secrets.rs`, `crates/am-core/src/secretname.rs`, `crates/am-engine/Cargo.toml`, `Cargo.lock`.

---

## Security review checklist (`plan-m28.md` §4 & Lead amendments L1–L6)

| Area | Status | Evidence |
|---|---|---|
| **L1 In-process runtime & credential entry** | PASS | Bots run on dedicated `bot-storage` + `bot-network` threads inside `am-engine` (`bots/mod.rs`, `bots/service.rs`). `BotSecret` (`bots/api.rs:27-51`) has no `Clone`/`Display`/`Serialize`, prints `[redacted]` in `Debug`, and zeroes bytes on `Drop` via `black_box`. Iced inputs use `plain_input(...).secure(true)` (`screens/bots.rs:64`, `access.rs:64`), excluding typing/paste from undo history (`bot_tests.rs::secure_input_excludes_undo_and_redacts_messages`). Drafts clear on `Esc` and navigation away (`app.rs:956-960`). |
| **L2 / AMN-205 Token storage & disclosure** | PASS | Credentials use a dedicated `SecretStore` facade (`bots/storage.rs`) under `bot/{platform}/{id}/{token\|app}` and `bot/local/{hash}/hmac`, never written to `connections.json`, `app.json`, `audit.jsonl`, logs, or agent env. Trait boundary (`Arc<dyn SecretStore>`) is preserved for future service isolation. Setup screen explicitly discloses the AMN-205 same-account Windows Credential Manager limitation, platform server visibility, and lack of Telegram E2EE (`screens/bots.rs:272-277`). No code or report claims full same-user OS isolation. |
| **`am-helper` exclusion of bot tokens** | PASS | `am-helper` calls `am_engine::secrets::run_helper` -> `run_helper_with` (`secrets.rs:260-355`), which reads `AppState.secret_names`, enforces `secretname::validate_name` (`^[A-Z][A-Z0-9_]{0,63}$`, rejecting `/` and lowercase), and always prepends `secret/`. Bot slots are never saved via `Secrets::save`, never in `AppState.secret_names`, and unreachable even with forged `app.json`. (See S4 to add a dedicated negative test.) |
| **L3 Sealed state & audit integrity** | PASS | `connections.json` (grants, cursors, replay `seen`, sessions, routes) is HMAC-SHA256 signed (`Signed { version: 1, state, mac }`) with constant-time verification (`subtle::ConstantTimeEq`, `storage.rs:180-191`). Tampered/corrupt/future-version files fail closed (`Invalid bot storage`). `Store::open` rejects relative paths, symlinks, and any path inside/containing `.agentmonitor`, and acquires an exclusive `fs4` lock (`owner.lock`). Audit writes (`audit.jsonl`, 1 MiB rotating, 3 backups) precede every reply; audit write failure stops admission (`fixtures.rs:637`). |
| **Outbound-only transport safety** | PASS | Zero new listening ports or inbound sockets in `bots/`. All adapters build `reqwest::Client` with `redirect(Policy::none())`, `no_proxy()`, and explicit timeouts. Discord `gateway_url` (`discord.rs:198-212`) and Slack `endpoint` (`slack.rs:47-63`) restrict scheme to `wss://`, allowlist official hostnames, and reject ports/userinfo. Telegram validates token charset and never logs URLs. Mentions/embeds/unfurls/markdown previews are disabled on all three platforms. |
| **Allow-list & DM-only enforcement** | PASS | Empty allow list denies all verbs including `/help` (AC-2.1). Unknown senders get at most one `"Not authorized. Your user ID is {id}."` per rolling hour across restarts (AC-2.2). All denials (including groups/channels/bots) are audited without requiring a floor (AC-2.3). Strict DM + human checks enforced in adapters and `auth.rs:212-230` (Telegram private `chat.id == from.id`, ignores forwards/edits/business; Discord `context == 1`, `channel.type == 1`, no `guild_id`/`member`; Slack `conversations.info` `is_im`, peer match, rejects MPIM/shared/enterprise + `users.info` human/team check). View users cannot write (`commands.rs:51`); hidden projects are never disclosed. |
| **Username takeover & Telegram contact** | PASS | First username match creates a 5-min `Candidate` and rejects the command; only desktop-confirmed `bound_id` grants access. Reusing a bound handle under a different ID is denied as `"identity mismatch"`, blocked in `Pending::bind` (`r.bound.is_none()`), and shown in UI as `"Owner changed · Access denied"` with only `"Dismiss"` (`access.rs:200-220`). Telegram contact requires a fresh one-use `(sender, dm)` challenge, `owner == sender`, `!forwarded`, HMAC'd phone digest, and local confirmation (`auth.rs:175-204`). Phone is disabled on Discord/Slack with distinct reasons (`access.rs:6-14`). |
| **Revocation & generation fencing** | PASS | Grant removal/edit increments `revision`, clears `pending` candidates and buffered `answers`, drops unauthorized `selected` projects, and prunes `routes` by grant `epoch` (`settings.rs:321-343`). `BotHub` monotonic `fence` immediately stops old `Runner` tasks and `Lane` calls. `receipts.rs::authorized` rechecks card `enabled`, expiry, `epoch`, `bound == user`, `operator`, and project scope before every terminal notice and agent reply. |
| **Stale replay (>5 min & L4 Socket Mode)** | PASS | `auth.rs:265-272` accepts age `<= 300s` and future skew `<= 60s`, rejecting `> 300s` with `"Message expired. Send it again."` for authorized DMs. Dedup keys (`event:{id}` + Slack `invocation:{team}:{trigger}`) persist 48 h and fail closed at 100,000 entries without evicting fresh entries. Per L4, Slack uses no `views.open` modal; live Socket Mode receipts are stamped at receipt (`slack.rs:297,139`) and deduplicated by envelope + invocation fingerprint. |
| **Queue & reply isolation** | PASS | All 9 local commands (`/projects`, `/use`, `/agents`, `/agent`, `/board`, `/limits`, `/usage`, `/queue`, `/help`) + `/cancel` produce zero queue/job/PTY work (`rows.rs::gate_local_commands_produce_zero_work_and_no_pty_write`). Submissions (`/send`, `/ask`, `/summary`) enqueue `QueueItem::prompt(QueueSource::User, wrapped)` with `Delivery::Idle` (no `Steer`, no `top`, no `prd_id`, no permission-prompt bypass, no custom/app-duty targets), enforce 4,000 UTF-8 byte cap, reject control/escape/bidi chars, leading `/`, registered secrets (`mask_text`), and bot tokens (`store.guard`). US-6 hooks `finish_agent_post` after `chat_append` (no `chat_mirror_done`), requires exact 32-hex `in_reply_to`, matching `agent`, `instance`, `project`, live `Delivered` proof, and active operator grant; consumes route atomically (`Phase::Closed`); never uploads attachments (allowlisted safe basenames only). |
| **MIT licence compatibility** | PASS | All newly added direct and transitive crates in `crates/am-engine/Cargo.toml` and `Cargo.lock` were checked against their manifests: `MIT`, `MIT OR Apache-2.0`, `Apache-2.0` (`sync_wrapper`), `Apache-2.0 OR BSL-1.0` (`ryu`), `Apache-2.0 OR ISC OR MIT` (`hyper-rustls`), `MIT OR Apache-2.0 OR Zlib` (`lru-slab`), and `CDLA-Permissive-2.0` (`webpki-roots`). Zero GPL/AGPL/LGPL/MPL dependencies. |

---

## Ranked findings

### Must-fix (0)

None. No blocking correctness, security, or licence defects were found.

### Should-fix (6)

1. **S1 — Stray 0-byte file at repo root (`app/fixtures.rs`):** An untracked empty file `app/fixtures.rs` exists in the working tree. Delete it before committing or packaging so it does not pollute the repository.
2. **S2 — Replay table growth from unlisted senders (`crates/am-engine/src/bots/auth.rs:235-256`, `dispatch.rs:43`):** `c.seen.insert(...)` runs before per-sender rate limiting and before checking whether the sender is authorized, and `dispatch.rs` writes `connections.json` on every event. An unlisted spammer who discovers the bot handle could add up to 100,000 entries over 48 h (triggering fail-closed `"replay capacity"` for authorized users) and cause unnecessary disk rewrites. Consider applying per-sender rate limiting before `c.seen.insert`, and skipping `c.seen` persistence for silently denied unlisted senders.
3. **S3 — Slack `app_token` omitted from `probe()` reflection check (`crates/am-engine/src/bots/settings.rs:124-129`):** `probe()` checks that `me.{id,name,scopes}` do not contain `c.token.expose()`, but does not check `c.app_token` for Slack. While `field()` and `store.guard()` still screen outbound values, adding the same check for `c.app_token` closes the gap symmetrically.
4. **S4 — Missing explicit `am-helper` forged `app.json` negative test (`plan-m28.md` §4):** Static analysis confirms `am-helper` cannot access `bot/*` slots, and `fixtures.rs:76` checks `mem.get("secret/bot/...")`, but an explicit test invoking `secrets::run_helper_with` with forged `bot/...` entries in `app.json` `secret_names` and mixed secret lists should be added to lock down the boundary against future regressions.
5. **S5 — Legacy Discord apps where `bot["id"] != app["id"]` (`crates/am-engine/src/bots/discord.rs:399`):** `Client::test` requires `bot["id"] == *id`. Modern Discord bots share their application ID, but some legacy Discord applications have a distinct bot user ID (`app["bot"]["id"] == bot["id"] != app["id"]`). Relaxing `bot["id"] != *id` to verify `app["id"] == *id` and `app["bot"]["id"] == bot["id"]` (when present) avoids false rejections on legacy bots.
6. **S6 — Very strict `prose()` sanitizer may over-withhold benign agent answers (`crates/am-engine/src/bots/commands.rs:148-167,256`):** `prose()` calls `sanitize(&check, usize::MAX, false)`, which replaces the entire US-6 reply with `[withheld for privacy]` if it contains `/`, `%`, `=`, `$`, `` ` ``, or any `word.ext` substring (e.g., `50%`, `1/2`, `v0.2.3`, `main.rs`). This is fail-closed and security-safe, so it does not block merge, but expect frequent withheld replies during live testing and consider tightening path/URL/secret detectors rather than rejecting single punctuation characters in prose.

### Follow-ups (2)

1. **F1 — Documentation & notices (W / AMN-204):** In `docs/connections.md` / user docs, carry forward the AMN-205 same-account Windows Credential Manager disclosure, note the L4 Slack Socket Mode reconnect replay behavior from official Slack docs, and retain third-party licence notices if shipping a notice bundle (`Apache-2.0` / `CDLA-Permissive-2.0`).
2. **F2 — User-only live platform verification (`plan-m28.md` §8):** Run the manual live checks on Telegram, Discord, and Slack (≤10 min setup, ≤5 s status/queue latency, real permissions, Telegram contact/backlog, Discord slash visibility + late DM, Slack workspace install + `/am` collisions + reconnect freshness) before final release announcement.

---

## Small fixes verified

- **AMN-193 (Open preview):** `App::finished_draft` (`crates/am-app/src/app/update/prd_ai.rs:469-480`) and `generate_page` (`crates/am-app/src/screens/prd_ai.rs:315-339`) cleanly surface **Open preview** on any final phase while the draft still exists (including cancelled/failed review fallback), with headless UI and real-engine tests.
- **AMN-208 (Handed-off limit check exclusion):** `Floor::is_limit_check_excluded` (`crates/am-engine/src/limits.rs:487`) skips `rec.handed_off_to.is_some()`, covered by `a_handed_off_agent_no_longer_triggers_the_five_minute_check`.
- **AMN-212 (Re-test fixes):** `pages()` separator guard (`commands.rs:199`), `reset_label` RFC3339 formatting (`bots/engine.rs:360-372`), and the three extra offline gates in `bots/rows.rs` are clean and verified in `docs/test-report-m28.md`.


---

## Polish re-review (AMN-216)

- **Card:** AMN-216
- **Reviewer:** `m28-polish-review` (Independent Code & Security Reviewer)
- **Date:** 2026-12-25
- **Verdict:** **MERGE-READY** (offline; user-only live platform verification remains separate per `plan-m28.md` §8 and `test-report-m28.md`)
- **Build/test gates:** Inherited green from AMN-215 (`docs/test-report-m28.md` §Polish re-test: `cargo fmt`, strict workspace `clippy -D warnings`, `am-core`, `am-engine`, `m28_independent`, `am-app` all green; no cargo builds run here).

### Resolution check (S1–S6)

| Finding | Status | Verification |
|---|---|---|
| **S1 — Stray `app/fixtures.rs`** | **RESOLVED** | Confirmed absent (`Test-Path app\fixtures.rs` is `False`; clean `git status`). |
| **S2 — Replay table growth & disk rewrites from unlisted senders** | **RESOLVED** | `Pending::admit` (`crates/am-engine/src/bots/auth.rs:265-343`) enforces DM/human/installation, dedup, `Payload::Ignore`, freshness, and per-sender rate limit (`>= 30`/min) before `record_seen`, and invokes `record_seen` only for bound rules, configured handle matches, or unbound Telegram phone challenges. Unlisted senders never insert into `c.seen`. `Service::handle` (`crates/am-engine/src/bots/dispatch.rs:41-59`) skips `connections.json` saves on silent denials (`Verdict::Deny(_, None)`) when `revision` and `seen.len()` are unchanged, while persisting authorized `c.seen` entries and the 1/hr `"Not authorized"` throttle before replying. Replay protection remains HMAC-signed, constant-time verified, and fail-closed at `> 100,000` entries. Covered by `bots::fixtures::s2_unlisted_spammer_cannot_fill_seen_or_rewrite_storage`. |
| **S3 — Slack `app_token` reflection in `probe()`** | **RESOLVED** | `validate_identity` (`crates/am-engine/src/bots/settings.rs:19-33`, called from `probe()` at line 129) symmetrically rejects any `me.id`, `me.name`, or `me.scopes` entry containing either `c.token.expose()` or `c.app_token` (`Some`), returning only static `Err("Invalid identity")` with zero token byte leakage. Covered by `bots::settings::tests::probe_identity_rejects_reflected_token_and_app_token`. |
| **S4 — `am-helper` forged `app.json` negative test** | **RESOLVED** | `secrets::tests::s4_helper_never_lists_or_exposes_forged_bot_credentials` (`crates/am-engine/src/secrets.rs:826-880`) writes forged `bot/Telegram/123/token` and `bot/Slack/456/app` entries into `app.json` alongside a valid secret and directly exercises `run_helper_with` for both `list` (omits `bot/*`) and `run` (single and mixed lists return exit code `3`, spawn nothing, and leak zero secret bytes). |
| **S5 — Legacy Discord `bot["id"] != app["id"]`** | **RESOLVED** | `Client::test` (`crates/am-engine/src/bots/discord.rs:390-405`) validates numeric `bot["id"]`, `bot["bot"] == true`, `app["id"] == *id`, and `app["bot"]["id"] == bot_id` when present, allowing legacy Discord apps with distinct bot user IDs while rejecting wrong `app["id"]` or mismatched `app["bot"]["id"]`. Covered by `bots::discord::tests::s5_test_supports_modern_and_legacy_bot_ids_and_rejects_mismatch` and `rejects_wrong_application_preserves_unrelated_commands_and_respects_429`. |
| **S6 — Strict `prose()` over-withholding** | **RESOLVED** | `prose()` (`crates/am-engine/src/bots/commands.rs:327-354`) normalizes newlines and screens via `has_common_secret_or_unsafe(&check, 8)` (masking, secret prefixes/keywords, long mixed-alnum token heuristic, control/bidi chars, URL schemes/invites, env values `>= 8` chars) and `has_local_path(&check)` (UNC/extended `\\`, `~/` / `~\`, Windows drive paths `X:\` / `X:/`, Unix top-level and multi-segment absolute paths), while permitting benign prose (`50%`, `1/2`, `v0.2.3`, `main.rs`, `a = b`, `` `foo` ``). `field()` and `copied_name()` retain full strict `sanitize()`, and `Service::send` continues to enforce `store.guard()` on every outbound message. Covered by `bots::commands::tests::s6_prose_allows_benign_text_and_withholds_paths_urls_secrets_and_unsafe` (also exercised via `m28_independent`). |

### Ranked findings (Polish re-review)

- **Must-fix (0):** None.
- **Should-fix (0):** None.
- **Nits (1, non-blocking):** In `crates/am-engine/src/bots/discord.rs:710`, the legacy test case's `panic!` message says `"expected modern bot test to succeed"` (copy-paste from line 699). Purely cosmetic.
- **Regressions / stray files / licences:** None. No new crate dependencies were added in the polish pass; `Cargo.toml`/`Cargo.lock` remain MIT-compatible as verified in AMN-203.
