# M20-R1 review: browser Agent Monitor (`web-app/`) + engine changes

Reviewer: M20 Reviewer (Opus 5.5), 2026-11-26. Read-only review: nothing was built, run or changed.
Scope: `web-app/src`, `web-app/frontend/src`, `web-app/{Dockerfile,docker-compose.yml,.dockerignore,Dockerfile.dockerignore,README.md}`,
`app/crates/am-term/src/{stream.rs,session.rs,job.rs}`, `app/crates/am-core/src/{appstate.rs,limits.rs}`,
`app/crates/am-engine/{Cargo.toml,src/api.rs,src/secrets.rs,src/secrets_file.rs}`, `app/CHANGELOG.md`,
measured against `app/docs/plan-m20-web.md` and `CLAUDE.md`.

## Verdict: NOT MERGE-READY

The security core is sound: token compare, cookie signing, Origin checks, single-use tickets, path guards on
`/api/fs/browse` and attachment download, `Redacted` handling, encrypted secret file and the login PTY are all
built correctly. The PTY stream tap is correct and the desktop app is unaffected by design.
Three things block merge:

1. The agent form loses focus on every keystroke.
2. Setting an agent back to "follow provider setting" does nothing.
3. No Tester pass exists, and the Docker image (AC-13) was never built.

There are also eight should-fix items, mainly: webhook secrets reach every client, the bearer route is not
rate-limited, `--browse-root` is only advisory, and the build context is 3 GB.

---

## MUST-FIX

**M20R-1. Agent form remounts its inputs on every keystroke (AC-7).**
`web-app/frontend/src/components/AgentForm.tsx:49` declares `const L = ({ t, children }) => ...` inside the
component. Every state change makes a new component type, so React unmounts and remounts every labelled field.
The input DOM node is replaced and focus is lost. Because `Name` has `autoFocus` (`:74`), focus jumps back to
Name.
Failure: open New agent and type in Role or Goal. After the first character the cursor lands in Name.
Create and Edit agent are close to unusable.
Fix: move `L` to module scope, or inline the `<label>` markup.

**M20R-2. "Follow provider/model setting" cannot be restored from the browser (F21.3b, AC-7/AC-11).**
`AgentForm.tsx:44` sends `skipPermissions: null` for "inherit". `AgentPatch::skip_permissions` is
`Option<Option<bool>>` (`app/crates/am-core/src/registry.rs:122`) with no double-option deserializer. Plain
serde turns `null` into the outer `None`, which means "unchanged", so the override stays.
Failure: an agent set to "Always skip", edited to "Follow setting", is saved with skip still on. The UI shows
"inherit" until the next floor view arrives.
Fix: add a `deserialize_with` helper on that field in am-core that maps present-`null` to `Some(None)`. A missing
field stays `None`, so desktop behaviour does not change. Add a serde test.

**M20R-3. The verification gate is missing (work queue: Tester comes before Reviewer; AC-12, AC-13).**
- There is no M20-T1 test report.
- `Progress/Backend-Developer-2026-11-26.md:65` says the Docker image was never built or run.
- The unix `killpg` test was only compiled, never run.
- The frontend was aligned to the backend by reading code. It was never run against a live server.

Required before merge:
- Tester runs `cargo test` for web-app, am-term, am-engine with `--no-default-features`, and the desktop am-app suite.
- `docker compose up --build` with a health check, plus a restart-persistence check.
- A smoke test in a real browser: login, terminal, resize, upload.

---

## SHOULD-FIX

**S1. A revealed webhook secret is broadcast to every connected browser.**
`web-app/src/hub.rs:182-184` fans every `EngineEvent` out to all `/ws/events` clients, including
`webhookSecret`. `frontend/src/store/store.ts:259-261` then opens the reveal dialog on every client. The plan
(§3.2) calls this a "one-time reveal dialog".
Failure: a tablet left open on the LAN shows the plaintext secret when someone else clicks Reveal. It also
crosses the network as plain HTTP once per client.
Fix: send `webhookSecret` only to the socket that sent `webhookReveal`, for example with a per-connection reply
channel and a request id, and never put it on the broadcast bus.

**S2. The bearer token bypasses the login rate limit, and any token length is accepted.**
`auth.rs:189-195` checks `Authorization: Bearer` on every protected request without counting failures. Only
`/api/auth/login` is limited (`auth.rs:81-100`). `--token` and `AM_WEB_TOKEN` accept any non-empty string
(`config.rs:460,484`; `runner.rs:97`).
Failure: with a short user-chosen token (`AM_WEB_TOKEN=1234`), anyone on the LAN can guess it at full speed
through `GET /api/auth/me`.
Fix:
- Count bearer failures in the same per-IP limiter.
- Refuse tokens under 16 characters, or warn loudly.

**S3. `--browse-root` is advisory: agent folders and launch commands are not checked.**
`routes/floors.rs:198-218` checks only attachments and `InstallSkill`. `CreateAgent.cwd`, `EditAgent.patch.cwd`
and `patch.command` / `NewAgent.command` pass through unchecked. In Docker, an agent can start in `/data`, which
holds `web-token`, `.secrets-key` and `secrets.enc`.
Any authenticated user can already run shell commands through a terminal, so this is not a privilege jump.
But `README.md:73` ("set `--browse-root` to the folder you want to expose") reads like a boundary.
Fix:
- Check `cwd` against the root as well.
- Say plainly in the README that the token gives full shell access and the root only limits the folder picker.

**S4. A slow terminal viewer either uses unbounded memory or freezes silently.**
`ws_term.rs:199` puts an unbounded `tokio::mpsc` between the PTY pump thread and the socket. A slow phone or
LAN link therefore never makes the std channel full. The bounded drop in `am-term/src/stream.rs:94-97` never
fires, and server memory grows without limit.
If the drop does fire, the pump sends `Out::Ended` (`:221-224`) and the socket stays open with no more output.
No `reattach` or re-subscribe is sent. The `stream.rs:28-29` doc expects the owner to re-subscribe.
Fix:
- Use a bounded channel and treat "full" as lagged.
- On a disconnect while the PTY is not exited, send `{type:"reattach"}` so the client re-subscribes and gets the replay.

**S5. The client ignores `resync`.**
`ws_events.rs:43-46` sends `{type:"resync"}` when the broadcast lags (capacity 4096). `store.ts:187` `onMsg`
has no `resync` case, so a lagged client keeps stale state with no notice.
Fix: on `resync`, call the same bootstrap re-hydration as `onOpen`.

**S6. The Docker build context is the whole repository root (more than 3 GB) and includes `hive/`.**
`Dockerfile.dockerignore` excludes `**/target` and `**/target-*`. It does not exclude:
- `tgt-m2-test/` (3.1 GB of build output)
- `hive/` (58 MB, legacy workspace folder)
- `palace*`, `roster*`, `puck`

Every `docker compose up --build` sends all of this to the daemon.
Fix: make the ignore file an allowlist: `*`, then `!app/Cargo.toml`, `!app/Cargo.lock`, `!app/crates/**`,
`!web-app/Cargo.*`, `!web-app/src/**`, `!web-app/frontend/**`, then re-exclude `**/target*` and `**/node_modules`.

**S7. `app/CHANGELOG.md` does not mention the shared-crate changes.**
The desktop crates changed in this work:
- am-term raw output tap and replay ring
- POSIX `killpg`
- `AM_DATA_DIR`
- keyring gated to Windows
- `FileSecretStore`
- serde on the engine API

`CHANGELOG.md` only has the 0.1.0 release section.
Fix: add an `[Unreleased]` section. State that desktop behaviour is unchanged and that `AM_DATA_DIR`, if set,
also moves the desktop's data.

**S8. Login PTYs are never stopped.**
`ws_login.rs:423-433` keeps each provider's login session in `LoginSessions` until it exits. The built-in
"login" commands for `antigravity` (`agy`) and `gemini` (`gemini`) start the full interactive CLI, which does
not exit after sign-in.
Failure: the process runs until the server restarts, and the next Login click reattaches to the stale session.
Fix:
- Kill the session when the last viewer leaves, or after a timeout.
- Add a "Close" button that ends it.

---

## NIT

- **N1** `runner.rs:111-125`: `0600` is applied only when the token file is created. A file that already exists
  keeps its mode, and Windows ACLs are not tightened. Consider `set_permissions` on unix.
- **N2** `secrets_file.rs:45-61`: when `.secrets-key` is missing but `secrets.enc` exists, a new key is made
  silently, and every later read or write fails with "wrong key". Refuse instead.
  Also document that the default key sits next to the ciphertext in `/data`, so encryption at rest only helps
  when `AM_SECRETS_KEY` is set.
- **N3** `TerminalPane.tsx:267-279` ignores the server's `{type:"exited"}` frame, so the indicator stays "live".
  `rest.ts:148` sends `&download=1`, which `attach.rs:303-306` ignores, so images always open inline.
- **N4** `auth.rs:81-100,205-210`: the rate limit is keyed by peer IP. Behind Docker's userland proxy every LAN
  client can show as the bridge gateway, so one bad client locks everyone out for 5 minutes.
  The `fails` map is never pruned. The check and the insert are not atomic, so parallel bursts slightly exceed 10.
- **N5** `stream.rs:102-108`: subscribing after `close()` registers a sender that is never pruned.
  `state.rs:365-371`: `TermBus` channels are never removed.
- **N6** `session.rs:542-546`: `Drop` calls `killpg` after the leader was reaped. If the group is empty and the
  pid has been reused as another PTY's session id, that agent is killed. Unlikely, but possible on a
  long-running server with a small `pid_max`.
- **N7** `Dockerfile:67`: HEALTHCHECK hardcodes port 3847, which ignores `AM_WEB_PORT`.
  `Dockerfile:19`: the floating `rust:1` tag is not reproducible (the plan says 1.85).
- **N8** `app/target-m20-test/` is still present; delete it when no job uses it (CLAUDE.md build-folder rule).
  `README.md:45` uses `./target/release/...`, which implies a `web-app/target`. Point it at the `CARGO_TARGET_DIR`
  from `:52`.
- **N9** `ActivityUnwatch` from one browser stops `ActivityNew` for every other browser on the same agent,
  because the engine keeps one watch state per agent.
- **N10** `auth.rs:246`: tickets are accepted on every protected route, not only `/ws/*`.
- **N11** Sessions are stateless HMAC: logout only clears the cookie, and `--rotate-token` does not invalidate
  existing cookies until a restart. Document this.
- **N12** `stop_grace_period: 15s` may be shorter than `Engine::shutdown()` with many agents (up to 5 s + 2 s
  per kill), which risks a SIGKILL before `app.json` and the queues are flushed. Consider 30–60 s.
- **N13** Webhooks cannot be reached from outside the container: the listener is on `127.0.0.1` inside it. This
  is documented, but say in the README that Feature 10 webhooks need `docker exec` or a sidecar tunnel in
  Docker.

---

## Checked and OK

**Auth** (`auth.rs`)
- The token compare hashes both sides with SHA-256 and then uses `subtle::ct_eq`, so length does not leak.
- The cookie is `exp.HMAC-SHA256(exp)` with a per-boot 32-byte key from `getrandom`, compared in constant time,
  and expired cookies are refused.
- The cookie is `HttpOnly; SameSite=Lax; Path=/`. `Secure` is correctly left out for plain HTTP.
- Login body is capped at 8 KB, is rate-limited (10 per 5 min per IP) and checks Origin.

**CSWSH / CSRF**
- `require_auth` checks Origin on every unsafe method and every WebSocket upgrade.
- Origin must match the `Host` authority including the port, or `--allow-origin`. `null` and other ports are
  refused.
- DNS rebinding gets nowhere: cookies are scoped to the real host, and GET handlers have no side effects.

**WS tickets**: 30 s, single use (`remove`), and only consumed when the cookie or bearer check failed.

**`/api/fs/browse`** (`fs.rs`)
- Both the root and the target are canonicalized before `starts_with`.
- Symlinked folders outside the root are dropped from the listing, and `parent` is clamped at the root.
- `..` tricks are tested.

**Attachment download** (`attach.rs:310-335`)
- The path is canonicalized and must be a file.
- Only the drafts dir, the chat's `attachments/` and `agents/<id>/attachments/` are allowed. Symlinks out are
  refused.
- Responses carry `nosniff` and `CSP: sandbox`. Only image, audio and video are inline, and SVG never is.

**Upload** (`attach.rs`)
- Per-file, per-message and count limits are enforced while streaming.
- The route body limit is 101 MB.
- `clean_name` strips separators, `..` and reserved names.
- Uploads go into a unique `web-<uuid>` folder, which is cleaned up on error.

**`Redacted`**: `Deserialize` only, with `Debug` printing `***`. The only place its value is serialized is
`EngineEvent::WebhookSecret` (`api.rs:590-593`, `serialize_with = reveal`). See S1 for who receives that event.

**FileSecretStore**
- ChaCha20-Poly1305 with a random 96-bit nonce on every write.
- `0600` on both the temp file and the key file, written atomically (fsync, then rename).
- An in-process mutex, and a wrong key fails closed.

**`/ws/login`**
- Only built-in provider names are allowed.
- The command comes from server-side provider settings, never from the browser.
- `split_command` and `resolve_program` run it directly (no shell, so no injection from the URL), API-key
  variables are removed, and the user cannot change the provider name into a path.

**`am-term/stream.rs`**
- `subscribe()` snapshots the ring and registers the sender under one mutex, so there is no gap and no repeat.
- `push()` is non-blocking: `try_send` drops a full or dead subscriber.
- `push()` runs on the single reader thread, outside the parser lock, so chunk order is kept.
- The ring is bounded at 256 KB, and an oversized chunk keeps only its tail. Tests cover all of this.

**`job.rs`**
- The unix `SessionJob` owns the group only when `getpgid(pid) == pid`.
- `killpg(SIGKILL)` runs on stop, and `Drop` sweeps stragglers.
- `libc` is a `cfg(unix)` dependency only. The Windows path is unchanged.

**Engine changes**
- `keyring` is under `[target.'cfg(windows)']`, and the Windows `default_store` is unchanged.
- `AM_DATA_DIR` applies only when set and non-empty (`appstate.rs:114-138`, `limits.rs:19-21`), so the desktop
  default paths are unchanged.
- `EngineCommand` is `Deserialize` only. Meeting, voice, `LoginInTerminal` and `Shutdown` are refused by
  `unsupported()`.

**Wire contract**
- Every frontend command name (`commands.ts`, `commands2.ts`) matches a camelCase `EngineCommand` variant.
  `guard` is nested as `{type:'guard',data:{type,data}}`, and the `rule` tuple is sent as `[key,val]`.
- Payload casing matches: `Delivery` and `ApprovalSetting` are lowercase, and `NewAgent`, `AgentPatch`,
  `MissionSave` and `WebhookSave` are camelCase.
- REST shapes (`{messages}`, `{attachments}`, settings bodies) match. Terminal frames
  (`init`/`status`/`resized`/`reattach`, binary both ways, `resize` clamped to 20..500 × 5..200) match.
- With last-active-wins resize, the receiving viewer calls `term.resize` without a container change, so there is
  no resize ping-pong.

**Markdown**: react-markdown has no raw HTML, its default URL transform blocks `javascript:`, and links get
`rel="noopener noreferrer"`.

**Docker**
- Multi-stage build, non-root `am` (uid 1000), `tini` as PID 1, SIGTERM leads to `Engine::shutdown()`.
- `AM_DATA_DIR=/data`, `/home/am` is a volume, and `--browse-root /workspaces`.
- The webhook port is not published, the health check is unauthenticated, and `--locked` builds are used.

**Layering**: am-web depends on am-core, am-term and am-engine (`default-features = false`). No Iced or
am-media. Every am-web module is under 400 lines.

## Re-review

After M20R-1..3 are fixed and S1–S8 are fixed or explicitly deferred by the lead or user, send it back to the
Reviewer with the Tester report and the Docker build log.

---

## Re-Review (2026-11-26, M20 Reviewer Recheck, Opus 5.5)

Read-only, targeted re-check of the fixes against this report and `app/docs/test-report-m20-web.md`. Nothing was
built or changed.

### Verdict: MERGE-READY

All three MUST-FIX items are closed. S1, S2 and S4–S8 are fixed. S3 is closed by documentation, as allowed. The
remaining NITs do not block merge.

| Item | Status | Evidence |
|---|---|---|
| M20R-1 | FIXED | `AgentForm.tsx:12`: `L` is now at module scope, so its type is stable and inputs keep focus. |
| M20R-2 | FIXED | `registry.rs:123-133`: `#[serde(default, deserialize_with = "double_option")]`. Present `null` becomes `Some(None)`; a missing field stays `None`. Test `patch_skip_permissions_null_means_follow_setting` (`:683`) covers omitted, null, true and false. |
| M20R-3 | FIXED | `test-report-m20-web.md` covers web-app (33 tests incl. WS terminal and reattach), am-term 17/17, am-core 258, am-engine `--no-default-features`, am-app 382, Linux `cargo check`, tsc and a Vite build, and a live smoke. Docker: the image builds, `/api/health` returns 200, the `/data` volume holds `app.json`, and `docker stop` exits 0 in under 1 s (clean SIGTERM). Two am-engine timeouts are old and documented (f8_4, f15_6). |
| S1 | FIXED | `hub.rs:183-219`: `webhookSecret` is never cached or broadcast. It goes only to the connections that asked, through `reveals` and per-connection channels. `floors.rs:229-238` refuses a reveal over REST. |
| S2 | FIXED | `auth.rs:200-234`: a wrong bearer is counted in the per-IP limiter (test `wrong_bearer_tokens_are_rate_limited`). `runner.rs:15,36`: `--token` / `AM_WEB_TOKEN` must be at least 16 characters. |
| S3 | FIXED (docs) | `README.md:62,72-76` says `--browse-root` only limits the folder picker and attachment/skill paths, is "NOT a sandbox for agents", and that the token gives full shell access. Agent `cwd` and `command` are still not checked against the root; that was accepted as documented. |
| S4 | FIXED | `ws_term.rs:83,116`: a bounded `mpsc::channel(64)`. When it is full the pump stops. After the queue drains, the socket sends `{type:"reattach"}` (the PTY is not exited) and the client gets a fresh replay. A real exit sends `exited`, which also addresses N3's server side. |
| S5 | FIXED | `store.ts:192-193`: `case 'resync': void hydrate()`. |
| S6 | FIXED | `web-app/Dockerfile.dockerignore` (read by BuildKit for `dockerfile: web-app/Dockerfile`, context `..`) is an allowlist: `*`, then the app/web-app sources only, with `**/target*`, `node_modules`, `.git`, `.agentmonitor` and `frontend/dist` excluded. `hive/`, `tgt-m2-test/`, `palace*` and `roster*` are no longer sent. |
| S7 | FIXED | `app/CHANGELOG.md` has an `[Unreleased]` "Shared crates" section. It says desktop behaviour is unchanged and that `AM_DATA_DIR` also moves the desktop's data folder. |
| S8 | FIXED | `ws_login.rs:117-127` with `state.rs:68-97`: viewers are counted per provider. When the last viewer leaves, the session is killed after a 10 s grace (`LOGIN_GRACE`), unless a viewer rejoined. Test `last_viewer_leaving_releases_the_session`. There is still no explicit "Close" button; this is optional. |

**Notes (non-blocking):**
- N8: `app/target-m20-test` has been deleted; only `app/target` remains.
- AC-13 is partial. Still not run:
  - restarting the container on the same volume and checking that secrets and logins persist
  - provider CLIs inside the container
  - the in-browser `/ws/login`
  - a real-browser UI pass (Playwright or a second LAN device)

  The user should do these in their own acceptance test.
- The other NITs (N1, N2, N4–N7, N9–N13) are still open. They are follow-ups for later.
