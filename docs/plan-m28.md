# M28 | Remote control through Telegram, Discord and Slack (v0.2.3)

AMN-194 · Planner (m28-plan) · 2026-12-25 · PRD-2, board M28.2. Lead owns M28.1 (Open preview) separately.
No plan or mockup approval gate. Ship in order Telegram → Discord → Slack, all three in this release. US-6 is required. Direct messages only. Phone matching only on Telegram. No proactive alerts, remote lifecycle, Steer, approvals, attachments in, terminal access, LAN changes or new listening port.

## Lead amendments (2026-12-25). These win over every later section

- **L1. No separate Windows service in the build.** The bots run in the app process, on one runtime thread of am-engine. There is no am-bot-service crate, IPC, protected setup surface or OpenSecureSetup command. Credentials are typed into masked Iced fields and travel once to the engine in a wrapper type with a redacted Debug (zeroed on drop where practical), then live only in the credential store.
- **L2. Token storage baseline.** A separate typed facade over SecretStore with accounts `bot/{platform}/...`, never in AppState.secret_names, never reachable through am-helper, agent environments, logs, files or replies. Known limit: a program running as the same Windows user can still read Credential Manager on purpose, so the PRD line "not readable by agents" is not fully met. The user accepted that limit for 0.2.3 on 2026-12-25 (AMN-205); the setup screen and the docs must state it. Keep the vault behind a trait so a service can be added later. Nobody may claim full isolation in code, docs or reports.
- **L3. Grants, routes and replay state** carry an HMAC with a key kept in the same facade. A file that was edited outside the app fails closed and shows an error. The limit of L2 applies here too.
- **L4. No Slack "Working…" modal and no views.open.** A slash command received on the live socket counts as fresh at receipt; duplicates are removed by envelope and invocation fingerprint. The Slack task checks in the official docs whether Slack ever replays slash commands after a disconnect and reports it.
- **L5. Tasks.** B is the shared core with a fake transport and compiling stubs for all three adapters, plus all dependencies. The Telegram adapter is its own task G (crates/am-engine/src/bots/telegram.rs and telegram/**). G, C and E run at the same time after B. AC-1.6, AC-2.6 and AC-2.10 are tested in B with the fake transport and again in each adapter. scripts/** and packaging belong to lead.
- **L6.** The release blocker in section 4 is replaced by L2 and the user's answer.

## 0. What the code has today (checked)

Paths below start at crates/&lt;crate&gt;/src unless stated. Function names are the anchors.

| Where | Reuse and gap |
|---|---|
| am-engine/engine.rs | Engine::start_with owns the loop with Vec<(FloorId, Floor)>. open_folder and restore_tabs track tabs, open_untracked also exists. activate changes desktop focus. Join live floors to tracked tabs only. |
| am-engine/webhook_server.rs | WebhookServer::start runs tiny_http on a helper thread, poll drains requests, WebhookHub::pump sees every floor. Copy the channel pattern only. Bots never use its listener. |
| am-core/registry.rs, am-engine/floor.rs, api.rs | Registry::get gives AgentRecord including role, model and duty. Floor::view makes AgentView with runtime state, running, last_active, last_tool, model_detected, queue_len, tokens, context_pct and cost_usd. Preserve Option. |
| am-engine/board.rs, limits.rs, api/board_guard.rs | board_view maps cards. tick_limits maintains usage windows. Read GuardView.limits, including stale status and reset times. Never launch a provider poll to answer chat. |
| am-core/queue.rs, am-engine/composer.rs and queue.rs | QueueItem::prompt, Queue::add/save/cancel. composer_send → finish_add adds, logs and may try_wake_for_work. queue_view/flush_queues publish changes. can_deliver and try_deliver enforce idle delivery. Runtime prove/fail record outcomes. No general text byte cap found here. Automation MAX_TEXT and PRD AI limits belong to other flows. |
| am-engine/chat.rs, am-core/chat.rs | chat_post → finish_chat_job creates inbox messages which reconcile_inbox can batch. chat_from_agent resolves a thread if possible. finish_agent_post retains sent.in_reply_to even if resolution failed, calls chat_append and on_outbox_routed. chat_mirror_done also displays unrelated reports. Never forward the whole inbox. |
| am-core/appstate.rs, eventlog.rs | data_dir uses AM_DATA_DIR or normally %APPDATA%\AgentMonitor on Windows. default_path points to app.json. lock_app_json protects shared updates. Floor::log and append_rotating use LogEvent, register_mask and mask_text provide literal masking. A rejected stranger may have no floor. |
| am-engine/secrets.rs, secrets_file.rs, am-core/secretname.rs | default_store provides SecretStore, Windows KeyringStore uses Credential Manager, FileSecretStore is the encrypted alternative. Secrets::save registers command names in AppState.secret_names. account builds secret/{name}, webhook_account uses webhook/{id}. See §4. |
| am-app/app/view.rs, app/update/settings.rs, screens/providers.rs, screens/automations.rs | sidebar, content and titlebar are the entry points. Follow update_settings and the Automations controls. app/update/undo.rs and undo.rs must never capture credentials. bridge.rs Backend, engine_backend.rs and fake.rs separate Iced from engine types. |

## 1. One service for the desktop

A. Freeze an app-wide API first. Add am-engine/bots/api.rs exported through lib.rs. Engine::bot_command(BotCommand) returns admission or Busy, Engine::bot_events() drains BotEvents independently of FloorEvent, including when no tab exists. Add matching Backend methods and re-exports, real delegation and a demo implementation. No network or real store in demo, tests or untracked harnesses. Provide an explicit desktop startup hook after restore_tabs. Reserve an OpenSecureSetup command for service-owned credential and grant entry. Iced fields launch that surface and show only saved state in production. A compiling Off stub can answer Unavailable until B connects it. Freeze these shapes, including queue label mapping, before parallel work.

- Platform, BotState (Off, Connecting, Connected, Error{reason,retry_at}), Access, Principal, ProjectRef{opaque_id,label}, Grant{id,identity,access,projects,bound_id}, Candidate{id,observed_id,expires}, Attempt{platform,id,time,reason}, CardView{state,enabled,configured,identity,scopes}, ConnectionsView{revision,cards,grants,attempts,candidates,projects}. No credentials, paths or raw error bodies.
- BotCommand variants Test, Replace, Enable, DisableAll, Remove, SaveGrant, RemoveGrant, ConfirmBinding, RejectBinding, Refresh. Include platform, request id, expected revision and relevant payload. Test/Replace take opaque single-use vault handles from protected setup, represented by redacted wrappers, SaveGrant takes risk acknowledgement. BotEvent variants Snapshot, TestResult, Applied, Refused with request id and safe reason. No secret-bearing Debug or serializable UI action. Send a complete snapshot on changes.
- B. am-engine/bots/mod.rs owns BotHub::pump alongside WebhookHub::pump. Only the engine thread resolves a tracked floor and touches its queues. Snapshot per request from RAM after current tick, projecting permitted fields only. Stamp with monotonic time. Discard and refresh if older than 10 s at send. Reflect old provider data as stale with its actual check time. Never read fleet.json, switch tabs, start a sleeping tab for a read, or hold tab locks across I/O.
- In the isolated service (§4), run one dedicated Tokio runtime thread with a supervised task per enabled platform, independent send queues and heartbeat timers. Trait Adapter with async test, connect, next_event, acknowledge, send_page and close (generic runner per type). Typed Inbound carries platform, installed bot/team, event id, trusted creation time if present, sender id, username evidence, DM evidence, chat id, verb/args or contact. Interaction credentials and response URLs stay in the adapter. Outbound carries a private route handle, generation, request id, page and safe text. A fake implements the same trait.
- Bounded channels (128 each, separate control lane), at most eight requests per pump, per-sender ordering, fair round robin across platforms. A service-side storage worker serializes settings, keyring, audit and replay writes. Return durable admission before mutation, recheck authorization and generation in pump. Saturation refuses work without enqueue, record rejection, pause intake on audit failure and show Error. No waiting in tick or Iced. Budget under 1 s internal for a normal command, under 5 s end to end for status and queue insertion. Defer slow interactions at once.
- Persist enabled only after a successful save. On replacement invalidate generation, abort old reads/writes, clear old ephemeral handles, test and switch credentials, revalidate bot identity before restoring access. A different bot/team starts with empty grants. DisableAll fences every platform immediately, persists Off, drops outstanding responses and closes transports. Already accepted queue work remains local. Remove also deletes all credential slots and scoped state, reporting any cleanup failure until retried. Shutdown cancels tasks and joins off the UI path. Startup restores enabled cards after tabs are ready.
- Network loss → Error with next retry, then Connecting. Exponential 1, 2, 4, 8, 16, 32, 60 s cap plus bounded jitter, reset after stable connection. Respect longer Retry-After and per-route limits. Stop on explicit auth rejection, invalid configuration, missing required scope or reported conflict until corrected. Handle invalid sessions separately from invalid credentials. One per-machine OS lock keyed by platform and public bot identity. Multiple machines cannot always be detected. Never silently remove another webhook or disconnect another client.

### 1.1 Platform contracts (official documentation checked 2026-12-25)

- [Telegram Bot API](https://core.telegram.org/bots/api#getupdates) · [contact button](https://core.telegram.org/bots/api#keyboardbutton) · [sendMessage](https://core.telegram.org/bots/api#sendmessage). Test getMe and getWebhookInfo. Existing webhook or competing poll (409) → conflict, 401 → rejected. One HTTPS long poll, allowed_updates message, persist next offset after durable disposition, never skip pending updates blindly. Use message.date, update_id, chat.type private, chat.id == from.id, human sender. Ignore edits, business delegation, forwarded commands and media. Register setMyCommands for private chats. Send plain text with previews disabled. Never log request URLs.
- [Discord Gateway](https://docs.discord.com/developers/events/gateway) · [close codes](https://docs.discord.com/developers/topics/opcodes-and-status-codes) · [application commands](https://docs.discord.com/developers/interactions/application-commands) · [interaction deadlines](https://docs.discord.com/developers/interactions/receiving-and-responding). Verify bot via /users/@me and application via /applications/@me, match configured ID. Register owned global commands only with BOT_DM context (1), typed string options. Preserve unrelated commands. Gateway v10 JSON, Hello heartbeat with ACK watchdog, Identify, sequence and Resume, fresh session on non-resumable close. 4004 terminal auth, 4013/4014 configuration. Accept INTERACTION_CREATE command for our application, context 1, DM channel type 1, no guild, human user. Derive UTC from interaction snowflake. Defer within 3 s, edit original. For late delivery and answers use authenticated bot DM to the verified channel, never depend on the 15 minute interaction token. Disable mentions and embeds.
- [Slack Socket Mode](https://docs.slack.dev/apis/events-api/using-socket-mode/) · [slash commands](https://docs.slack.dev/interactivity/implementing-slash-commands/) · [conversation proof](https://docs.slack.dev/reference/methods/conversations.info/) · [messages](https://docs.slack.dev/reference/methods/chat.postMessage/). One workspace. Test auth.test for bot identity and apps.connections.open for app credential (connections:write), validate app/team on incoming envelopes. Require commands, im:read, chat:write, users:read for username lookup. Use fresh WSS URLs on refresh/disconnect. ACK envelope_id within 3 s including duplicates. Verify conversations.info is_im, peer == user_id, team matches installation, reject MPIM, shared or unknown channels. Never trust a D prefix alone. Use chat.postMessage in that DM with mrkdwn and unfurls off. invalid_auth, token_revoked, account_inactive or missing_scope stop retries.
- Slack command names share a workspace namespace. Register identical names where available and always offer /am &lt;verb&gt; &lt;args&gt; (also /am /help) for collisions. Normalize to the identical command and help text. Test both forms. Native slash payloads lack a dependable creation time. Do not invent one from trigger_id or receipt time. For unstamped commands exchange the short-lived trigger with [views.open](https://docs.slack.dev/reference/methods/views.open/) immediately after DM checks. Only success proves freshness. Show a dismissible “Working…” modal with “Result in this DM.”, no submit or extra confirmation. Expired → stale reply, already exchanged → deduplicate, other failures → refuse. Require interactivity enabled. Validate trigger latency and modal UX live. No proactive events.

### 1.2 Dependency choice

Compare the linked manifests and release histories. Size here means dependency surface, no measured binary delta.

| Option | Licence and maintenance signal | Trade-off on x86_64-pc-windows-gnu |
|---|---|---|
| [teloxide](https://docs.rs/crate/teloxide/latest/source/Cargo.toml) [releases](https://docs.rs/crate/teloxide/latest) | MIT, 0.17 release July 2025 | Broad typed API and dispatcher for a few HTTP methods. Disable unused features and native TLS if chosen. |
| [twilight-gateway](https://docs.rs/crate/twilight-gateway/latest/source/Cargo.toml) [releases](https://docs.rs/crate/twilight-gateway/latest) | ISC, 0.18 November 2026 | Maintains resume and heartbeats, adds model crates and still needs REST. Best fallback if Gateway tests fail. |
| [slack-morphism](https://docs.rs/crate/slack-morphism/latest/source/Cargo.toml) [releases](https://docs.rs/crate/slack-morphism/latest) | Apache-2.0, multiple 2026 releases | Socket Mode and typed Web API, another client stack with optional server features. Retain notices. |
| [reqwest](https://docs.rs/crate/reqwest/latest/source/Cargo.toml) and [tokio-tungstenite](https://docs.rs/crate/tokio-tungstenite/latest/source/Cargo.toml) | MIT OR Apache-2.0 and MIT respectively, published 0.13 and 0.30 lines | Share HTTP, WebSocket and TLS across adapters. Own platform JSON, retry and protocol changes. |

Choose the last row with handwritten platform requests, never handwritten TLS or frame parsing. Cargo.lock already contains Tokio, rustls and synchronous ureq. am-engine enables Tokio sync today. Add runtime, net and time, use minimal async client features and a consistent rustls provider (prefer ring if supported), no OpenSSL requirement. Check actual features, transitive licences, notices, native C/assembler tools, clean GNU link and portable size delta in B before freezing Cargo.lock. No GNU build or compatibility claim from planning. Do not let an SDK log URLs, bodies or headers.

## 2. Command contract

Literal English templates below. Braces are escaped data, ↵ means newline, lists repeat one row per item. No raw Markdown, links, pings or wide tables. Commands case insensitive, trim outer whitespace, preserve prompt interior. Use quotes around multiword /send targets, remainder for single-argument names. Map Discord options directly. Match exact ID then case-folded full name within permitted scope. Numbers refer to the last list for this principal, invalidate on roster change. Never interpret chat as a path.

| Command | Reply |
|---|---|
| `/projects` | Open projects↵{n}. {project} · {active} active |
| `/use <number or name>` | Selected {project}. |
| `/agents` | {project} · Agents↵{name} ({id}) · {state} · queue {depth} · last {utc} |
| `/agent <name>` | {project} · {name} ({id}) · {state}↵Queue {depth} · last {utc}↵{role} · {provider} · {model}↵Card {key} · {title} · {status}↵Tool {tool} · context {pct}↵Tokens {tokens} · estimated cost {usd} |
| `/board` | {project} · todo {t} · doing {d} · blocked {b} · done {f}↵{key} · {status} · {title} · {assignee} |
| `/limits` | {project} · Provider limits↵{provider} · {group} {window} · {pct} · resets {utc} · {freshness} |
| `/usage` | {project} · Current tokens↵{name} ({id}) · {tokens} |
| `/queue <agent>` | {project} · {name} · queue {depth}↵{item} · {kind} · {state} · {age} · {owner} |
| `/send <agent> <text>` | {project} · {name} · {item} · {disposition}. |
| `/ask <text>` | Same as /send to lead. |
| `/summary` | Same as /ask with the fixed prompt below. |
| `/cancel <item>` | Cancelled {item} for {name} in {project}. |
| `/help` | Commands↵{usage rows} |

View help rows are the first eight command signatures above in order then /help. Operator inserts the four write signatures before /help. Each row is exactly the first column. No extra privileges via aliases. /usage reads AgentView.tokens per non-archived agent, with no guessed totals. Same population for /agents including temps and app duties. Count Active only. Show sleeping/stopped via runtime flags, detected model before configured, tool name only. First assigned doing card by key, else first blocked, else “Card n/a”. Board rows doing then blocked by key. UTC ISO seconds, percentages include %, USD with $ and two decimals. Missing field “n/a” including unavailable windows (“{provider} · n/a”). Freshness “checked {utc}” or “stale · checked {utc}”. Queue order includes open failed and delivering items, opaque unique handles, age in whole seconds with s, owner “you” or “other”, no bodies.

- Empty replies “No open projects.”, “No agents in {project}.”, “Queue empty for {name} in {project}.”, zero board counts without detail rows. Missing selection “Choose a project with /projects and /use.” Closed selection “Selected project closed. Choose again with /projects and /use.” Clear it, never fall back. Allow explicit /use to replace it. For /projects append a fresh list after this notice. /help always works.
- “Project unavailable. Use /projects.” for hidden, invalid or stale choice. “Several projects match.↵{matching numbered rows}” changes nothing. Duplicate labels distinguish by number. “Agent unavailable. Valid agents↵{name} ({id})” includes only eligible live records for the command, or “No eligible agents.” Reject archived, ambiguous and unknown agents, exclude app duties from writes. “Item unavailable.” covers someone else's, absent, expired and in-flight items.
- “Operator access required.” for any forbidden write. “Usage: {signature}” for malformed permitted commands. “Unknown command. Use /help.” Unaddressed plain text, edits and group traffic get silence. “Text only. Use /help.” for unsupported attachments in an authorized DM. “Prompt limit is 4000 UTF-8 bytes.” for larger prompt bodies before wrapping (new remote queue rule, no change to local prompts). “Invalid prompt.” for control characters, terminal escapes or unsafe input. “Working…” on slow commands. “Busy. Try again.” on safe pre-admission failure. “Status unavailable. Try again.” for stale snapshots.
- Disposition in priority order “paused”, “waiting behind {n} items”, “queued”. Exactly one terminal notice per accepted item, “{project} · {name} · {item} · delivered.” or “{project} · {name} · {item} · failed: {reason}.” Safe reasons “delivery unconfirmed”, “agent unavailable”, “cancelled”, “queue error”. A successful remote cancellation doubles as its terminal notice. No repeat on local retry.
- /summary is operator-only. Queue to lead exactly “Summarize this project's current progress, blockers and next steps in at most six short lines. Use the board and current agent state. Do not change files, run commands or include paths, secrets or terminal text.” No temp or AI job. Normal queue timing, proof and answer routing.
- Answer “{project} · {name} · {item}↵{safe body}” with optional “↵Attachments: {safe basenames}”. No upload. Uncertain body becomes “[withheld for privacy]”. Sanitize before splitting. Pack complete rows up to 1,800 UTF-16 units including “({page}/{total})↵” for multipage replies, checking encoded platform limits too. Bound individual display fields with a visible ellipsis and stable ID, never drop an item. Split prose at grapheme boundaries. Split very long attachment lists into individual rows. Respect rate limits in order.

### 2.1 One mutation, two independent receipts

1. commands.rs parses into Query, Select, Cancel or Submit. Pure renderers accept DTOs only. Only Submit may create work. B extracts the ordinary append path from composer::finish_add for typed success/error and item id. QueueItem::prompt(QueueSource::User, wrapped), Delivery::Idle, no top, refs, PRD injection or force. Prefix “[{platform} user {id}]” then a generated high-entropy reply ID and instruction “Post your answer to user with in_reply_to set to {reply_id}.” Delimit the untrusted prompt. Never inject raw keystrokes or interpret control sequences, CLI slash commands or shell input. Restrict writes to validated interactive agent providers with safe multiline paste, reject unsupported custom shells. Preserve all delivery checks, pause rules and normal wake policy.
2. Reserve event and item IDs durably before add. Persist queue before acknowledging. On crash reconcile reserved IDs against saved queues, never blindly resubmit an uncertain operation. Report “Outcome uncertain. Check /queue.” on indeterminate writes. Keep ownership outside the floor. Cancel only queued matching sender, installation, project and grant revision via checked queue_cancel path. Invalidate remote answer routing on desktop edits, handoff to a different agent or cancellation. Treat desktop queue files as untrusted routing input.
3. Hook prove/fail and cancellation paths into a typed outcome stream keyed by item id, including removal and teardown. Persist one terminal transition before dispatch. No inference from queue disappearance. Buffer early answer until delivery proof. Retry explicit rate refusals, never blindly resend after ambiguous POST timeout. Audit unknown receipt. Exactly-once external delivery cannot be guaranteed after network ambiguity.
4. F hooks finish_agent_post after successful chat_append, using original sent.in_reply_to and stamped sender. Direct to user/inbox only. Compare exact random ID, original project, agent instance, delivered item and current grant, never text, time proximity, current selection or thread alone. No chat_mirror_done. Keep desktop post unchanged. First matching answer consumes route atomically, suppress replay, wrong sender, late or unrelated posts. Route survives restart up to 24 h after proof. Store no answer body in bot files. Sanitize copied attachment names after successful copy. No matching post means no invented answer.
5. Prove isolation with fake transport plus engine counters around Queue::add, wake requests, PTY injection, agent/temp starts and AI-job submission. Table-drive all commands, denials, paging, errors, Working, ACKs, receipts and forwarding on all platforms. Zero deltas for every app reply including /usage and /cancel (only existing item changes). For accepted /send, /ask, /summary assert exactly one normal enqueue for submission, then reset counters before rendering each notice. No extra work from rendering, retries or duplicate events.

## 3. Authorization, replay and storage

Apply transport authentication and size bounds, then DM and human proof, installation, durable deduplication, identity, freshness, rate, access, project grant and target. Cheap ingress throttling also protects identity lookup. Audit each rejection including silent ones. Recheck revocation synchronously before mutation and before each outbound page. Suppress even a delivery notice after revocation. Never disclose project existence before filtering.

- Principal = platform + bot id + workspace where applicable + immutable user id as strings. Empty list denies all. At most once per rolling hour per unknown principal, persisted across restart, “Not authorized. Your user ID is {id}.” No reply in groups. Never trust display name, mention text or payload arguments. Default view and explicit project subset (empty means none). All open projects including future ones requires explicit choice. Reject duplicate/conflicting principals. Operators acknowledge skip-permission risk before first save.
- Exact ID wins regardless of rename. Username uses platform account handle from verified user record, no fuzzy matching. First match creates a five-minute desktop candidate with observed ID. Reject command, owner confirms exact ID and revision locally, require fresh command. Persist ID only as authority. Different ID taking that handle is denied and shown as mismatch. Never silently rebind.
- Telegram phone entries use a private request_contact button “Share my own contact” offered during setup for a listed phone workflow without revealing matches. Require fresh one-use challenge tied to sender/chat, own contact.user_id == from.id, no forwarding markers, normalized international number matching exactly. Require desktop confirmation of ID also. Reject absent IDs, third-party or forwarded cards and plain typed numbers. No phone in audit. A contact is evidence, never a prompt.
- Pending binding is the only app permission confirmation. No per-prompt confirmation for trusted operators. Reject, expiry, restart, disable, grant edit/removal or platform replacement invalidate pending actions immediately. Drop stale asynchronous results by revision. Removing access blocks the very next command and outstanding remote responses. Existing local queue items remain visible for desktop cancellation.
- Rolling 30 commands/60 s per principal by default, including bad commands. “Rate limited. Try again in {seconds}s.” once per window, then silence. Dedup keys scoped by installation with Telegram update_id, Discord interaction id, Slack envelope_id plus stable invocation fingerprint (keyed digest of trigger and team, never raw trigger). ACK retries without repeating effects. Reject age >300 s at startup and reconnect, accept exactly 300 s, reject implausible future skew >60 s. “Message expired. Send it again.” only to authorized DMs. Slack trigger exchange can expire earlier. Persist replay markers for 48 h, reject older events by age or expired trigger. Never evict fresh entries to admit more.
- Project key is a random persistent id mapped locally to normalized canonical folder identity using engine folder_key conventions plus filesystem identity where available. Detect replacement, ambiguous aliases and path reuse, require new grant if identity changes. Session floor IDs and tab indices never persist as authority. Close invalidates numbered list and marks selection closed, even if reopened during session. On restore resolve only after restored tabs settle.

### 3.1 Files and upgrades

Under appstate::data_dir()/bots (service-owned protected subdirectory for the desktop installation), outside projects. Refuse unsafe overrides inside a floor. Single owner with exclusive lock, restrictive ACL, fsutil::atomic_write_json, schema version and serde defaults, preserve unknown keys. Missing files start empty and Off. Corrupt or future versions fail closed visibly, never overwrite. No app.json rewrite, old queues load unchanged. Rollback disable and remove credentials first.

| File | v1 shape and lifetime |
|---|---|
| connections.json | version, revision, cards[{platform,enabled,botId,teamId,applicationId,credentialSlot}], projects[{id,localIdentity}], grants[{id,platform,installation,kind,identifierRef,boundId,access,projectIds,all,ackAt}], ratePerMinute. Store sensitive phone values in private vault by reference. |
| sessions.json | version, selections[{principal,projectId,closed}], denial times, rolling rate timestamps, Telegram cursor, seen[{key,expires,state}], routes[{principal,grantRevision,projectId,agentId,instance,itemId,replyId,dmId,phase,notice,expires}]. No response URL, text or credential. Expire orphaned records after reconciliation. |
| audit.jsonl | UTC, platform, senderId, verb enum, outcome, reason code, optional opaque project/agent/item ids. Rotate like eventlog, retain three older files. Desktop Event log offers global bot filter even without tabs. Mirror scoped accepted prompts and outcomes via Floor::log with safe fields only. No stranger data sprayed across floors. |

Keep confirmation nonces and transient adapter handles in memory. Bind security-sensitive persisted grants, replay state and routes to authenticated storage controlled independently of agent writes (§4). An editable JSON grant must never suffice to authorize a sender.

## 4. Security boundary and review checklist

am-helper/src/main.rs dispatches secret to am_engine::secrets::run_helper. run_helper_with lists AppState.secret_names. run_command splits comma-separated names, checks known entries, fetches secretname::account and calls Command::env. A normal saved secret is deliberately usable by an agent. Never call Secrets::save for bot tokens. Reserve private bot/{platform}/{installation}/{slot}/{kind} accounts through a separate typed SecretStore facade. No helper verb, arbitrary account parameter, webhook alias, export or SecretsView entry. Test forged app.json names, mixed lists and direct guesses. Only isolated adapter and vault code receives decrypted tokens.

**Release blocker to prove in B.** [Windows Credential Manager](https://learn.microsoft.com/en-us/windows/win32/api/wincred/nf-wincred-credreadw) follows the caller's logon session. A prefix, same-user file ACL or encryption with a co-located key cannot isolate arbitrary unsandboxed same-user CLI code. Require an OS boundary for the literal PRD guarantee. Proposed Windows implementation is a separate restricted service identity owning the vault, authenticated state and network workers, with an app-side BotHub proxy. Keep the same adapter API. Use local authenticated IPC with fixed operations, no secret readback, no general HTTP proxy and no inbound TCP. Store only protected references in desktop data. Protect setup and grant edits via an owner-authorized isolated settings surface, authenticated IPC and protected installation, never a caller-supplied PID alone. Verify service lifecycle, profile/keyring access, credential entry, clipboard exposure and IPC against an agent-equivalent process. If secure provisioning cannot be supported in portable or installed mode, leave bots unavailable there and escalate to lead before claiming compliance. This adds packaging work and may conflict with ten-minute setup. Do not claim protection against administrators or a compromised OS.

Reviewer must verify each item with negative evidence.

- [ ] Bot slots inaccessible via helper list/run, environment, telemetry, AI jobs, command history, argv, undo, clipboard history, crash diagnostics and ordinary agent OS access. No plaintext temp files. Safe rotation stages a second slot, commits reference then purges previous slot. Exercise partial Slack save/delete and recovery. Disable redirects, ambient proxy credentials and HTTP tracing. Validate TLS and allowed platform hosts including reconnect URLs. Treat interaction tokens and signed URLs as secrets.
- [ ] Mask registered secrets before logging, including old and new values during rotation. Reject prompt containing known credential values before queueing. Never pass tokens to the floor for masking. Use vault-side filtering for bot credentials. Keep raw request/errors out of Debug and logs. Exercise synthetic canaries across every sink.
- [ ] Outbound allowlist of structured fields. No terminal, tool arguments, queue bodies, environment maps or raw diagnostics. Normalize controls and Unicode, mask known secret and environment values, credentials, assignments, URLs, drive/UNC/extended, POSIX and home paths before paging. Strip both separator styles from attachment names. Suppress suspicious rows' values or whole unsafe prose. Test split boundaries, obfuscation, mentions and formatting. Free text can encode unknown secrets. Document residual risk and block unsafe output.
- [ ] Deny wrong bot, workspace, peer, group, forged contact, stale grant, unknown project, cross-sender cancellation, duplicate or late event, malicious agent reply and revoked in-flight work. No agent-authored grant or destination. No raw terminal control, CLI command dispatch, permission bypass or bot settings command.
- [ ] Audit failures and startup corruption fail closed. Inspect file ACLs, restart, crash points, overload, retry caps, no-network Off, shutdown and no new listener. Check dependencies, licence notices and transitive GNU builds. Hold MERGE-READY for unresolved security gaps.

## 5. Screens and states for the Designer

- design/connections-m28.html. Settings → Connections, independent of selected tab. Three cards in build order. Off by default, Connecting with cancel, Connected with bot identity, Error with safe platform reason, next retry or repair action. Separate Test pending/success/failure from enabled state. Masked write-only fields, saved badge, Replace, Remove with confirmation, toggle and always reachable Disable all. Test never enables or registers commands. Include missing scope, invalid credential, conflict, offline, throttled, unavailable secure storage and failed deletion.
- Each guide shows create, minimal scopes and DM settings, paste securely, Test, add ID, enable and /help. Telegram BotFather and contact button, Discord Developer Portal bot and app ID with application commands and Gateway, Slack app and bot tokens, slash registrations, interactivity, Socket Mode and reinstall for scope changes. Explain servers see project names, titles and answers, Telegram bot chats lack end-to-end encryption, PC must stay awake and operators can prompt agents that skip permissions. Empty list warning allows enable for ID discovery.
- design/access-m28.html. Rejected attempts → Add prefilled ID, grant editor, view default, explicit projects, first operator acknowledgement, username and phone confirmation/expiry, mismatch, revoke. Discord phone disabled “Discord bots cannot read phone numbers.” Slack “A profile phone does not prove ownership.” Show empty projects, validation and keyboard focus. Header links to Connections when any enabled, “Bots {connected}/{enabled}” plus text error count. Hide when all off. Show narrow stacked and wide layouts, light/dark tokens, tab order, focus, accessible status and no colour-only state.
- design/chat-m28.html. Phone examples for each adapter, both access levels, no agents, ambiguous/closed selection, pagination, stale request, denial, queue wait, fail, cancellation, delivery and separate US-6 reply with safe attachment names. Include /usage, /summary and Slack collision form. Use fictional IDs and blank credential controls only.

## 6. Task split and strict ownership

Lead reviews drafts in docs/m28-briefs and starts agents. No shared file has simultaneous writers. Paths here relative to app. Every developer owns tests alongside their code. Later handoffs transfer ownership only after the previous task exits.

| Phase | Task | Exclusive writes |
|---|---|---|
| Design | D | Three HTML files in §5. No user gate. |
| 1 contract | A | crates/am-engine/src/{lib.rs,engine.rs,bots/mod.rs,bots/api.rs}, crates/am-app/src/{bridge.rs,engine_backend.rs,fake.rs,fake_bots.rs}. Freeze screen, log and queue DTOs including FakeBackend fixtures. |
| 1 parallel | B | crates/am-core/**, crates/am-engine/** except frozen bots/api.rs, new crates/am-bot-service/**, root Cargo.toml, Cargo.lock and scripts/** for secure provisioning. Core, broker, audit, queue, Telegram and transport harness. No helper changes required. |
| 1 parallel | U | crates/am-app/src/** only, including bridge wiring after A. All three cards and header, log and queue rendering, demo tests. No manifests. Report API gaps to lead for serialized A amendment. |
| 2 serial | C then E | C owns crates/am-engine/src/bots/discord.rs and discord/**, E owns sibling slack.rs and slack/**. B supplies registered compiling stubs and common dependencies. Adapter fixtures under each module. |
| 3 | F | crates/am-engine/src/{bots/**,chat.rs,protocol.rs} except frozen api.rs and platform modules, crates/am-engine/tests/bot_answers.rs. US-6 and US-7 plus parity. B reserves outcome hooks and route IDs from day one. |
| Verification | T then R | T owns new crates/am-engine/tests/m28_*.rs and docs/test-report-m28.md. R owns docs/review-m28.md only. Defects return to original owner serially. |
| Rollout | W then lead | W owns docs/{architecture.md,run.md,connections.md}. Lead owns versioning and packaging after handback. |

## 7. Acceptance criteria (Tester)

Owner builds the test. T independently verifies each row with isolated app data, fake clocks, secret stores, adapter transcripts and real engine queues. Run shared cases on all three transports. R checks §4. These are planned tests, not results.

| PRD | Owner | Observable assertion |
|---|---|---|
| AC-1.1 | U | Three cards, correct fields, guides, tests, default Off and no traffic. |
| AC-1.2 | U | Fake success shows name, invalid scope shows safe reason without enabling. |
| AC-1.3 | U | Drive all four states, errors and mixed header counts. |
| AC-1.4 | B | Toggle and replace mid-poll, old generation cannot enqueue or reply. |
| AC-1.5 | B | Restart restores only enabled cards after tab restore. |
| AC-1.6 | B | Fake clock increases delays, reconnects, stops on rejection or conflict. |
| AC-1.7 | B | Remove disconnects and deletes both Slack slots, surface delete failure. |
| AC-2.1 | B | Empty grants reject every verb including help. |
| AC-2.2 | B | Unknown ID gets only own ID once per hour across restart. |
| AC-2.3 | B | Inspect every denial including groups for UTC, ID and platform without floor. |
| AC-2.4 | B | Rename approved account, same ID still accepted. |
| AC-2.5 | U | Confirm username then reuse it under another ID, deny and display mismatch. |
| AC-2.6 | B | Accept only fresh matching self-contact, reject forwarded, missing or foreign ID. |
| AC-2.7 | U | Phone control unavailable with distinct reasons on Discord and Slack. |
| AC-2.8 | B | View writes and hidden project list, number, name and detail probes fail. |
| AC-2.9 | B | Revoke during pending confirmation and queued callback, next command denied. |
| AC-2.10 | B | Reject Telegram group, Discord guild/group DM, Slack MPIM/channel and unknown peer. |
| AC-3.1 | B | Filter tracked open tabs, verify numbering, basename and Active count. |
| AC-3.2 | B | Select by number and name, restart, isolate sender, platform and workspace. |
| AC-3.3 | B | Assert active_floor unchanged while selecting and querying background tab. |
| AC-3.4 | B | Close selected tab, require reselection even with one remaining tab. |
| AC-3.5 | B | Duplicate name lists permitted matches only and preserves selection. |
| AC-4.1 | B | Compare every non-archived row including temps with AgentView. |
| AC-4.2 | B | Compare detail and card, missing metrics n/a and estimated cost label. |
| AC-4.3 | B | Fixture all statuses, count each and list doing/blocked assignees. |
| AC-4.4 | B | Compare windows, reset times, stale flags and missing provider values. |
| AC-4.5 | B | Change state and advance clock past ten seconds, refresh before reply. |
| AC-4.6 | B | Long Unicode lists reassemble to all original IDs once with intact rows. |
| AC-4.7 | B | Synthetic secrets, paths, environment and terminal canaries absent in every page. |
| AC-5.1 | B | One labelled idle FIFO item for valid send, no bypass. |
| AC-5.2 | B | Ask targets selected lead only. |
| AC-5.3 | B | Verify project, target and each queued, paused and behind disposition. |
| AC-5.4 | B | Proof, failure, cancellation and replay each yield one terminal result. |
| AC-5.5 | B | Unknown, ambiguous, archived names show eligible choices with zero adds. |
| AC-5.6 | B | Replay event during reconnect and restart, one persisted queue ID. |
| AC-5.7 | B | Busy and permission PTY fixture sees no typing or forced delivery. |
| AC-5.8 | B | 4000 bytes accepted, 4001 and multibyte overflow rejected with limit. |
| AC-5.9 | B | List open items, cancel own queued only, reject foreign or delivering. |
| AC-5.10 | U | Observe labelled queue and matching safe event in desktop log. |
| AC-6.1 | F | Two concurrent senders, reverse answer order, exact private destinations plus desktop posts. |
| AC-6.2 | F | Reject missing/wrong ID, sender, floor, mirrored done, revoked and replayed replies. |
| AC-6.3 | F | Copied attachments show safe names only, no upload call. |
| AC-7.1 | F | Compare view/operator help snapshots, include usage and restrict summary. |
| AC-7.2 | F | Unknown, bad quoting and missing arguments return contracted help or signature. |
| AC-7.3 | F | Same normalized transcripts on Telegram, Discord and Slack, plain text never submits. |

Additional gates for T and R

- A/B/U verify old settings, queues, demo, no tabs, first operator warning, keyboard, narrow layout, undo exclusion and zero outbound activity before enable. B tests 30/31 rolling boundary, age 300/301, forged state, restart crash recovery and no inbound socket. C/E verify deadlines, reconnect, missing intents/scopes, HTTP 429 and Slack collisions. F tests §2.1 counters for all replies, /usage parity and exactly one operator summary to lead.
- T records measured fake latency under slow peers, UI and engine responsiveness, serial engine suite, evidence per row and any skipped live case. Recheck lead's M28.1 Open preview separately. No real platform traffic in automated tests.

## 8. Risks and live verification

Highest risks are same-account access, accidental disclosure in generated prose, hijacked operator accounts, duplicate consumers and stale replies. See §§1–4 for fail-closed cases. An operator can cause substantive local changes through an agent. Disable all and revoke platform credentials after suspected compromise. Downstream provider throttling, app sleep and agents that omit reply IDs can delay or prevent answers. Show the local audit outcome without promising delivery. Slack native name collisions and freshness checks need live validation. Treat unsupported native names as an AC-7.3 exception to report, never silently claim parity.

Only the user runs live checks with their own bots after simulated PASS and security review. Never request credentials or screenshots containing them. On each platform time setup from guide to /help (≤10 min), check real identity and permissions, discover ID from rejection, compare view and operator, group refusal, two tabs and two senders, /usage and /summary, prompt queue and status ≤5 s on a normal connection, proof then correlated reply. Try sleep/reconnect, revocation, disabled restart, removal and platform-reported conflict on disposable installations. Check Telegram native contact and offline backlog, Discord command visibility and late DM, Slack workspace approval, trigger exchange, /am and command collisions. Record timing and redacted outcomes only. T distinguishes simulated results from user results. R signs off after fixes. W documents verified limitations.

## 9. Build and run

From app follow docs/run.md. Developers put C:\msys64\mingw64\bin first on PATH, set CARGO_PROFILE_DEV_DEBUG, CARGO_PROFILE_TEST_DEBUG and CARGO_INCREMENTAL to 0, use assigned private target, stop below 12 GB free and clean their own build output at handoff. Run cargo fmt --all -- --check, cargo clippy -p &lt;crate&gt; --all-targets -- -D warnings and cargo test -p &lt;crate&gt; for every changed crate, appending -- --test-threads=1 for am-engine. Test against temporary AM_DATA_DIR and fake transports or 127.0.0.1 only. Never disturb the running desktop. No commits. Lead builds the portable archive, installer and checksum via scripts/package.ps1 after Tester PASS and Reviewer MERGE-READY.
