# Milestone 7 plan: shared inbox ("Chat", Feature 17)

Planner (Fable 5.2), 2026-11-15, card AMN-24. Same shape as `plan.md` section 3.10 and its milestone 6 task list. Plan only: no code, no mockups. `plan.md` is not changed by this file; the pointers god should merge are in section 9.

Sources: `CLAUDE.md` (Feature 17, user decisions of 2026-11-15, priority order), `plan.md` sections 2, 3.6 to 3.10, 4, 5, 6, `architecture.md`, `architecture-review.md` (items 4 and 5), `review-unfinished-milestones.md` section 4 (Q14, Q15, R7.1 to R7.8), card AMN-24, and a read of the code as it is today (`am-engine\src\api.rs`, `router.rs`, `composer.rs`, `index.rs`; `am-app\src\bridge.rs`, `app\update\`, `screens\`).

No user review gate: Features 16 and 17 are pre-approved and the Designer's defaults stand. Open questions (section 8) each carry a default; nobody waits for them.

## 1. Decisions this plan builds on

| Decision | Source |
|----------|--------|
| Two chat boxes: one for the user's posts and posts addressed to the user; one for every agent "done" report. Agent-to-agent traffic is not shown. | User, 2026-11-15 (Q14) |
| "Ask me" lists every open question, with or without a card. | User, 2026-11-15 (Q15, on card AMN-24) |
| Posting reuses the composer of milestone 6 (text, attachments, the attachment record). | `plan.md` 3.10, milestone 7 stub |
| The doubled command type is removed first (architecture review item 4), with item 5 beside it. | `plan.md` 3.10 last line, dispatch |
| Posts addressed to agents go through their queues (Feature 12). | Feature 17 |
| No Slack in version 1, so the chat has no outside transport. | User, 2026-11-15 |

Words used below. **Chat**: the screen (the name "inbox" already means each agent's `inbox\` folder, R7.1). **Post**: one entry in the chat. **Box**: one of the two lists on the Chat screen, **You** and **Done reports**. **Thread**: a post and its replies.

## 2. Design

### 2.1 What already exists

- `EngineCommand::SendUserMessage { to, act, subject, body }` writes a message from `user` into an agent's `inbox\`; the queue types it when the agent is idle, with source `user` (`router.rs` `send_user_message`, `USER_SENDER`). The old compose dialog in `screens\messages.rs` is its only user.
- The router refuses `to: "user"` today ("unknown recipient"), so an agent cannot write to the user except through a card question.
- Card questions: `humanQA` on a card, `AskView`, `EngineCommand::AnswerAsk { card, index, text, chosen }`, the Ask me screen, the open-question badge on a tab (`screens\tabs.rs`).
- Composer (milestone 6): `ComposerUi` per agent on `Tab`, `screens\composer.rs`, `app\update\composer.rs`, `attach.rs`; engine `composer.rs` with copy jobs on a helper thread (`poll_copies`), limits and the attachment record of `am-core\attachment.rs`. An agent's outbox message may carry `attachments` (M6-B05).
- `screens\md.rs` draws headings, lists, quotes and fenced code; inline marks are stripped.
- The floor-wide Messages screen shows agent-to-agent traffic. It stays as it is: that is where such traffic is read.
- The "unread" tab badge of `plan.md` 3.8 was never built; the tab has badges for running agents, open questions and failures.

### 2.2 The two boxes

One store, two views. Which box shows a post is worked out from the post, never saved.

| Box | Shows | Not shown |
|-----|-------|-----------|
| **You** | Every post by the user. Every post an agent addressed to the user (`to: "user"`, alias `"inbox"`). Every question for the user, with or without a card. | Agent-to-agent messages |
| **Done reports** | Every message with act `done` from any agent or temp, whoever it was sent to (the orchestrator, another agent, the user). Read-only list. | Everything else |

- A `done` sent to the user is one post that shows in both boxes; it is counted as unread once (in You).
- A thread is drawn in a thread pane beside the boxes: the first post, the replies oldest first, and its own composer. In a box only the first post of a thread is a row; it shows the number of replies and a dot when a reply is unread.
- Newest at the bottom in both boxes. The engine sends the newest 100 posts of a box; "load older" brings 100 more (paging, R7.5).

### 2.3 The post

New `am-core\src\chat.rs`. One JSON object per line in `chat\posts.jsonl`:

```json
{ "type": "post", "id": "2026-11-15T16-21-51-990Z-cb965c", "time": "<ISO 8601>",
  "from": "user | <agent id> | app", "fromName": "<name at post time>",
  "to": ["lead"], "tag": "post | report | question | done",
  "subject": "", "body": "<markdown>", "work": "AMN-24",
  "inReplyTo": "<post id>", "thread": "<id of the first post of the thread>",
  "attachments": [ { "kind": "image", "name": "shot.png", "path": "<absolute>", "size": 182340, "source": null } ],
  "deliveries": [ { "agent": "lead", "message": "<message id>" } ],
  "message": "<id of the routed message this post mirrors>",
  "ask": { "card": "AMN-12", "askedAt": "<ISO>" } }
```

| Field | Rule |
|-------|------|
| `id` | Same format as a message id (time first), so ids sort by time. |
| `from`, `fromName` | `user`, an agent id, or `app` (guardrail questions, milestone 5). The name is saved so a post still reads well after the agent is removed. |
| `to` | Who it was addressed to: agent ids, `["all"]` for the whole floor, `["user"]` for an agent's post. For a mirrored `done` it is the original recipient. |
| `tag` | From the act (R7.2): user post = `post`; agent `done` = `done`; agent `query` or `request` to the user = `question`; any other act to the user = `report`. A card question is `question`. |
| `inReplyTo`, `thread` | Threads are one level deep: a reply to a reply joins the same thread. Both are left out for a first post. |
| `attachments` | The record of `plan.md` 3.10. The files live in `chat\attachments\<post id>\`. |
| `deliveries` | Only on a user post: the message each addressed agent got. It links an agent's reply (`in_reply_to` = that message id) back to the thread. |
| `message` | Only on a mirrored agent message: its id, so a message is never mirrored twice. |
| `ask` | Only on a question that lives on a card. The card stays the single place where its answer is stored (R7.2). |

Two more line types in the same file keep it append-only:

```json
{ "type": "close", "post": "<question post id>", "by": "<reply post id or null>", "time": "<ISO>" }
{ "type": "expire", "post": "<post id>", "time": "<ISO>" }
```

`close` ends a question that has no card (answered by a reply, or dismissed). `expire` records that a post's attachment copies were removed (section 2.8).

### 2.4 On-disk files

Added under `<project folder>\.agentmonitor\` (`FloorLayout::chat_dir()`, `chat_posts()`, `chat_state()`, `chat_attachments(post)`):

```
chat\
  posts.jsonl              every post, close and expire line; append-only; written by the app only
  state.json               read markers: { "schema": 1, "lastRead": { "you": "<post id>", "reports": "<post id>" } }
  attachments\<post id>\   copies of files and images attached to a post; written by the app only
```

File rules:
- The app is the only writer of `chat\`. Agents post through their `outbox\`, as for any message.
- A line is added with `fsutil::append_line` (as `log.jsonl`); `state.json` with `atomic_write_json`.
- A half-written last line (crash while appending) is skipped at load and logged; the rest of the file loads.
- No rotation in version 1. The whole file is read at floor open (target: 20 000 posts in under 1 second, measured in M7-T02); a size warning and rotation belong to hardening (milestone 9).
- `Message` (inbox file) gains `chatPost` (`serde(default)`, left out when empty): the id of the user post it came from. It is what rebuilds a post after a crash and what ties a reply to its thread.
- Settings (`settings.json`, defaults, each `serde(default)`): `chatAttachmentDays` 30, `chatConfirmFloorPost` true.
- Reserved agent names (R7.1): `user`, `inbox`, `all`, `broadcast`, `lead`, `orchestrator`, `app`, `chat`. Creating or renaming an agent to one of them is refused (`registry.rs` `validate_new`, only `lead` is guarded today). On a floor that already has such an agent, the reserved meaning wins in `to` and a `settings` warning event is written at floor open.

Every new field has a default, so a `queue.json`, an inbox file, an outbox file, `settings.json` and `tasks.json` written before milestone 7 load unchanged, and a floor with no `chat\` folder opens with two empty boxes.

### 2.5 The user posts

The chat composer is the milestone 6 composer in "chat" mode: the same text box, attachment buttons, chips, limits and draft handling; no Send and Steer switch (a chat post is always delivered when idle; Steer stays in the composer under a terminal); one extra row of address chips.

| Topic | Rule |
|-------|------|
| Address | Chips above the text: one agent, several, or **Whole floor**. No chip: the post goes to the orchestrator (`lead`), and the box says so ("to the orchestrator"). |
| Who can be addressed | Every agent that is not archived, temps included. An archived agent is not offered. A stopped or paused agent can be addressed: the message waits in its queue. |
| Whole floor | Same recipients as `broadcast` has today (every agent that is not archived). Before sending, a dialog names the count and warns that every one of them is woken and uses tokens (R7.3). Setting `chatConfirmFloorPost` turns the dialog off. |
| What each agent gets | One message from `user` in its `inbox\` (act `request`, `subject` = first line of the text cut at 80 characters, `body` = the text, `work` when the thread has one, `in_reply_to` when it answers that agent's message, `chatPost` = the post id), and through that a queue item of source `user`. It is typed when the agent is idle, in queue order; it passes a `constrain` pause like any user item. |
| Wake text | After the message: `Reply to the user with "to": "user" and "in_reply_to": "<message id>".` Attachments follow as in `plan.md` 3.10. |
| Order of steps | (1) New post id. (2) Attachments copied on a helper thread (section 2.8). (3) One message per recipient written to its inbox. (4) The post line appended, with `deliveries`. (5) Events to the UI. A failed copy posts nothing and delivers nothing, and the reason shows in the composer. |
| Crash between 3 and 4 | At floor open, a message from `user` whose `chatPost` is not in `posts.jsonl` rebuilds the post from the message (text, recipients found so far, attachments). |
| Delivery state | Each recipient chip on a user post shows `queued`, `delivered`, `failed` or `cancelled`, read from the message index (`index.rs`), not saved in the post. A message whose record is gone shows `delivered`. |
| Cancel and edit | The message can be cancelled in that agent's Queue tab like any queued item (`inbox\.cancelled\`); the post stays and the chip shows `cancelled`. A post cannot be edited or deleted in version 1. |
| Queue full or agent gone | The post is still written; that recipient's chip shows `failed` with the reason. |
| Reply in a thread | The address defaults to the author of the post being answered (for a reply in the user's own thread: the thread's first recipients). The chips can be changed. |

### 2.6 Agents post (file protocol)

| An agent writes to its `outbox\` | The app does |
|----------------------------------|--------------|
| `"to": "user"` (or `"inbox"`), any act | Appends a post (tag from the act). No inbox file, no queue item, **no agent is woken** (R7.3). The outbox file goes to `outbox\.sent\`. |
| the same, with `in_reply_to` | The post joins a thread when the id is a post id, or the id of a message that carries `chatPost`, or the id of a message already mirrored. Otherwise it is a first post. |
| the same, with `attachments` | Files and images are copied to `chat\attachments\<post id>\` through the composer's copy jobs; a folder stays a path. A missing path or a limit sends the outbox file to `outbox\.failed\` with the reason (as M6-B05). |
| act `done` to any agent | Delivered as today, and mirrored once as a post with tag `done` (`message` = its id). It shows in Done reports only. |
| act `done` to `user` | A post only; shows in both boxes. A temp is still torn down on it, as on any `done`. |
| `"to": "broadcast"` | Unchanged. The user is not part of a broadcast. |
| `"delivery": "now"` to `user` | Ignored (there is nothing to interrupt). |

- The breaker's `repeat` rule counts a post to the user like any outbox message; the `ping-pong` rule does not (the user is not an agent).
- An agent that is paused, constrained or over budget can still post to the user: the post types into no terminal.
- The generated `PROTOCOL.md` gains a part "Talking to the user": the address `user`, that it wakes nobody, how tags come from the act, `in_reply_to` for threads, that `done` reports are shown to the user without being addressed to them, and when to use a card question (work is blocked on the answer) instead of a `query` (a quick question).

### 2.7 Questions and "Ask me"

One rule for both screens: **a question is open in the chat exactly when it is open in Ask me**, and an answer given on either screen shows on the other.

| Kind | Where it lives | How it gets into the chat | Answer |
|------|----------------|---------------------------|--------|
| Card question (Feature 5; also the guardrail questions from `app`) | `humanQA` on the card in `tasks.json` | When the board scan finds a new open entry it appends one question post (`ask` = card and `askedAt`; never twice for the same entry). | Stored on the card only, under the board lock (`Board::answer`, the path `AnswerAsk` uses). After the card is saved the app appends a reply post from the user to the thread, whichever screen the answer came from. Options are answered with buttons in the thread, as on Ask me. The agent gets the answer through its queue, as today. |
| Question with no card | A post with tag `question` (an agent's `query` or `request` to `user`) | It is the post. | The user's first reply in the thread: delivered to the asking agent as a user message with `in_reply_to`, and a `close` line is appended. "Dismiss" closes it with no reply. No options: an agent that needs options uses a card. |

- `AskView` gains `source` (`card` or `chat`) and `post` (the post id, always set); `card`, `index` and the card fields are empty for a chat question. Ask me lists both kinds in one list, oldest open first, and each row has "Open in chat".
- Answering a chat question from Ask me sends `ChatPost` with `in_reply_to` = that post; answering a card question from the thread goes through the same engine method as `AnswerAsk`. There is one code path per kind, not one per screen.
- A card question answered by an agent editing `tasks.json`, or removed with its card, closes in the chat at the next board scan (the thread shows "answered on the card" or "card removed").
- The tab's open-question badge and the Ask me count now count both kinds.

### 2.8 Attachments of a post

The record, the kinds, the ways in, the limits and the draft files are those of `plan.md` 3.10. What changes is who owns the copies: the post, as 3.10 allowed for.

| Topic | Rule |
|-------|------|
| Where | `chat\attachments\<post id>\<name>`; one copy however many agents are addressed. |
| What an addressed agent reads | A hard link to that copy at `agents\<id>\attachments\<message id>\<name>` (same disk, no extra space), so the milestone 6 rule "readable with no permission prompt" and its deletion rules keep working unchanged. When a hard link cannot be made (file system without them) the file is copied instead. |
| An agent's post | Copied to `chat\attachments\<post id>\`; nothing goes into an agent folder. |
| In the UI | A chip with name and size; "Open" and "Show in folder" hand the path to Windows. No picture is drawn inside the chat in version 1 (the UI does not read floor files). |
| Removal | The chat's copies are removed `chatAttachmentDays` (30) after the post; an `expire` line is appended and the chips read "expired". The agents' links follow the milestone 6 rules (cancelled message, agent removed, temp torn down). The user's originals are never touched. |

### 2.9 Unread counts (R7.6)

| Where | Counts |
|-------|--------|
| You box | Posts and thread replies in the You box, not written by the user, newer than `lastRead.you`. |
| Done reports box | `done` posts newer than `lastRead.reports` that are not also in the You box. |
| Sidebar entry "Chat" | Both numbers: You in the accent colour, Done reports muted. |
| Tab bar | A new "unread" badge: the You count only. The open-question badge stays and counts both kinds of question. Done reports do not raise the tab badge. |

- A box is marked read (`ChatMarkRead`) when it is on screen, the window has focus and the list is at the bottom. While the user has scrolled up, new posts stay unread and a "n new" pill jumps to them.
- A thread reply is read when its thread pane is open.
- The markers are in `chat\state.json`; counts are worked out from them at floor open, so they survive a restart. Floors in background tabs keep counting.

### 2.10 Markdown (R7.4)

The supported subset, in posts and in Ask me: headings (`#` to `###`), bullet and numbered lists, quotes, fenced code blocks, inline code, bold, italic, links (shown as text, opened in the browser on click). Anything else is shown as plain text. Tables, images and HTML are not drawn.

How: Iced is pinned at 0.14.0, which has a `markdown` widget behind the feature `markdown`. M7-F02 tries it first; when it does not fit the theme tokens, `screens\md.rs` is extended with inline marks instead. Either way `md.rs` stays the one place that draws markdown.

### 2.11 Commands, events, views

All in `am-engine\src\api.rs`. After M7-B01 the UI sends these types directly; no copy in `bridge.rs`, no `map_*` for them.

| Item | Shape |
|------|-------|
| `EngineCommand::ChatPost` | `{ to: Vec<String>, text, attachments: Vec<AttachmentRef>, in_reply_to: Option<String>, chosen: Vec<usize> }`. Empty `to` = the orchestrator; `["all"]` = whole floor. `chosen` holds option indexes when it answers a card question with options. |
| `EngineCommand::ChatClose` | `{ post }`: dismiss a question that has no card. |
| `EngineCommand::ChatMarkRead` | `{ box_: ChatBox, upto: String }` |
| `EngineCommand::ChatLoad` | `{ box_: ChatBox, before: Option<String>, limit: usize }`; also `ChatLoadThread { thread }`. |
| `EngineCommand::SendUserMessage` | Removed, with the compose dialog in `screens\messages.rs`. `ChatPost` replaces it. |
| `EngineEvent::Chat(ChatEvent)` | `Page { box_, posts: Vec<PostView>, has_older }`, `Thread { thread, posts }`, `Post(PostView)` (new or changed), `Unread(ChatUnread)`, `Refused { reason }`, `CopyFailed { reason }`. |
| `PostView` | The post fields plus what is worked out: `in_you`, `in_reports`, `replies`, `unread`, `open_question`, `ask: Option<AskRef>` (card and index, options, recommended, multi), `deliveries: Vec<{ agent, name, state, reason }>`, `attachments` with `expired`. |
| `FloorView.chat_unread` | `ChatUnread { you, reports }`, so a background tab's badge is right. |
| `AskView` | `source`, `post` (section 2.7). |
| Event kinds (`eventlog.rs`) | `chat-post` (from, to, tag, attachment count, thread), `chat-answer` (post, source `card` or `chat`), `chat-close`, `chat-refused` (reason); new filter group "chat". |

### 2.12 Where the code goes

`architecture.md` section 7. Nothing is added to `floor.rs`, `app.rs`, `engine_backend.rs` or `fake.rs` beyond one call each.

| Crate | New or changed |
|-------|----------------|
| `am-core` | New `chat.rs`: the line types, tag from act, which box, thread rules, load (skips a torn last line) and append, read markers, unread count, paging; unit tests beside it. `message.rs`: `chatPost`. `layout.rs`: the four paths. `registry.rs`: reserved names. `eventlog.rs`: the kinds. `settings.rs`: the two settings. `board.rs`: nothing new (the answer path exists). |
| `am-engine` | New `chat.rs`: `struct Chat` owned by `Floor` (posts in memory, thread and message maps, markers, open questions, dirty flag) with `chat_post`, `chat_from_agent`, `chat_mirror_done`, `chat_sync_asks`, `chat_answer`, `chat_close`, `chat_mark_read`, `chat_load`, `chat_sweep`, `flush_chat`; called from `Floor::handle` (one arm per command) and `Floor::tick`. `router.rs`: the `user` address and the `done` mirror (one call each into `chat.rs`). `composer.rs`: a copy job whose target is a post folder, and the hard links. `board.rs`: one call to `chat_sync_asks` after a scan and after an answer. `protocol.rs`: wording. `api.rs`: section 2.11. `index.rs`: nothing new (delivery state is read from it). |
| `am-app` | New `screens\chat.rs` (boxes, rows, thread pane), `app\update\chat.rs` (`ChatMsg`, `ChatUi` on `Tab`), `fake_chat.rs` (seed posts and a minimal answer for the demo; no rules). `composer.rs`, `screens\composer.rs`, `app\update\composer.rs`: the target of a draft becomes `Agent(id)`, `Chat` or `Thread(post)`, and chat mode. `screens\md.rs`: section 2.10. `screens\ask.rs`, `screens\tabs.rs`, the sidebar: counts and links. `screens\messages.rs`: the compose dialog is removed. `Screen::Chat` in the navigation. |

### 2.13 The first task: one command type (architecture review items 4 and 5)

Today `am_app::bridge::EngineCommand` (about 35 variants) copies `am_engine::api::EngineCommand` (about 40) with small renames, and `engine_backend.rs` maps them by hand in `send`. The chat would add five commands to both. So before any chat code:

| Step | Change |
|------|--------|
| 1 | `Backend::send(floor, am_engine::EngineCommand)`. `bridge.rs` re-exports the engine's command and payload types, so screens and `app\update\*` still import only from `bridge` and `model`. |
| 2 | Commands that only the UI adapter answers become `Backend` methods: `term_input`, `term_resize`, `watch_terminal`, `read_log`, `read_fleet`. |
| 3 | The engine's `QueueAdd` gains `top: bool`; the adapter's `pending_top` (move after the fact) is deleted (item 5). |
| 4 | Call sites are converted one area at a time (`app\update\*.rs`, then the screens that build a command); payload renames are settled on the engine's names (`ArchiveAgent`, `enabled` and `max`, `NewAgent`, `Status`, `GuardCommand`, `AttachmentRef`). |
| 5 | `bridge::EngineCommand` and the `send` mapping in `engine_backend.rs` are deleted. `fake.rs` matches on the engine's command. |
| 6 | `architecture.md` is updated: the boundary in section 1, the rows of section 4, step 5 of section 7, the first two lines of section 9. |

Rules for it: no behaviour change; every existing test stays green; the view types of `model.rs` and their `map_*` functions are not touched (removing those mirrors is hardening, review item 7), but the chat's own views are used straight from `api.rs` with no mirror. It starts only when milestone 6 has passed review, because it rewrites the files milestone 6 is still changing, and no other `am-app` task runs beside it.

Item 5's other half, the provider PATH and login checks that run in `am-app`, moves to `am-engine\provider_login.rs` with the result as an event (M7-B02). It is small and touches no chat file.

New dependencies, `am-app` only: the Iced feature `markdown` (section 2.10) and the `open` crate for "Open" and "Show in folder" on an attachment chip. Nothing new in `am-core` or `am-engine` (hard links are `std::fs::hard_link`).

## 3. Tasks

Owners: DES Designer, BE Backend Developer, FE Frontend Developer, TST Tester. 15 tasks. Criteria codes are in section 5.

| ID | Owner | Task | Criteria |
|----|-------|------|----------|
| M7-D01 | DES | New `design\chat.html` with `design\mock-chat.js`, and the changes listed in section 4 (`folder-tabs.html`, `floor.html`, `ask-me.html`, `agent-detail.html`, `index.html`). Reuses `mock-composer.js` in chat mode. | F17.1-F17.7 |
| M7-B01 | BE | Refactor first, no behaviour change (architecture review item 4, section 2.13 steps 1 to 6): the UI sends `am_engine::EngineCommand`; UI-only commands become `Backend` methods; `QueueAdd` gains `top` and `pending_top` is deleted; `bridge::EngineCommand` and the `send` mapping are deleted; `fake.rs` matches the engine's command; `architecture.md` updated. Starts when milestone 6 has passed review; nothing else changes `am-app` while it runs. | AR4 |
| M7-B02 | BE | Architecture review item 5, the rest: provider PATH and login checks move from `engine_backend.rs` and `fake.rs` into `am-engine\provider_login.rs`; results arrive as an engine event; the real backend no longer imports from `fake.rs`. After M7-B01; beside any chat task. | AR5 |
| M7-B03 | BE | Formats in `am-core`: new `chat.rs` (line types `post`, `close`, `expire`; tag from act; which box; thread rule; load that skips a torn last line; append; read markers; unread count; paging), `chatPost` on `Message`, the four `FloorLayout` paths, reserved agent names, event kinds `chat-post`, `chat-answer`, `chat-close`, `chat-refused`, settings `chatAttachmentDays` and `chatConfirmFloorPost`. Unit tests: files written before milestone 7 load unchanged; 20 000 posts load in under 1 second. Beside M7-B01 (other crate). | F17.2a, F17.4b, F17.4f, F17.8 |
| M7-B04 | BE | The chat in the engine, new `am-engine\src\chat.rs` (`struct Chat` owned by `Floor`): load at floor open; `ChatPost` without attachments (address rules, one user message per recipient through the queue, the reply hint in the wake text, the post line, delivery state from the message index); `ChatLoad`, `ChatLoadThread`, `ChatMarkRead`; unread counts and `FloorView.chat_unread`; `EngineEvent::Chat` and `PostView`; `SendUserMessage` removed; rebuild of a post from a message with `chatPost` at open. After M7-B01 and M7-B03. | F17.1a, F17.1c, F17.2a, F17.2d, F17.3a-F17.3d, F17.3f, F17.6, F17.7a |
| M7-B05 | BE | File protocol: the router takes `to: "user"` and `"inbox"` (a post, no wake), threads from `in_reply_to`, the `done` mirror for every recipient, a temp's `done` to the user still tears it down; `PROTOCOL.md` part "Talking to the user". After M7-B04. | F17.1b, F17.2d, F17.4a, F17.4b, F17.4e, F17.7b-F17.7d |
| M7-B06 | BE | Questions: a card question becomes one question post (`chat_sync_asks` after each board scan); an answer from the thread or from Ask me goes through the one card path and adds the reply post; options by `chosen`; questions with no card open and close (`close` line, `ChatClose`); `AskView` gains `source` and `post`; the counts cover both kinds; a question answered or removed on the card closes in the chat. After M7-B04; beside M7-B05. | F17.5a-F17.5f |
| M7-B07 | BE | Attachments of a post (section 2.8): a copy job whose target is `chat\attachments\<post id>\`, hard link per addressed agent with copy as fallback, an agent's attachments to the user, limits and refusals, the 30 day sweep with the `expire` line. After M7-B04; beside M7-B05 and M7-B06. | F17.2c, F17.3e, F17.4d, F17.9 |
| M7-F01 | FE | Composer for the chat: the draft target becomes `Agent(id)`, `Chat` or `Thread(post)`; chat mode (no Send and Steer switch, the address chips row with agent picker and "Whole floor", the "to the orchestrator" hint); drafts kept per target on `Tab`. No change to the composer under a terminal. After M7-B01 and M7-D01. | F17.2c, F17.3a-F17.3d |
| M7-F02 | FE | Chat screen (`screens\chat.rs`, `app\update\chat.rs`, `ChatUi` on `Tab`, `Screen::Chat`, sidebar entry): the two boxes, post rows (sender, time, tag, work id as a link to the card, recipient chips with delivery state, attachment chips with Open and Show in folder), paging, the filters, markdown (section 2.10), `fake_chat.rs` for the demo. After M7-F01; needs the section 2.11 shapes in `api.rs` (M7-B04), can be built against `fake_chat.rs` before the engine is done. | F17.1a, F17.2a-F17.2c, F17.4c, F17.7a-F17.7d |
| M7-F03 | FE | Threads and questions: the thread pane with its composer; reply; option buttons and free text on a question post; "Dismiss"; Ask me lists both kinds with "Open in chat"; a question post links to its card. After M7-F02; needs the M7-B06 shapes. | F17.2d, F17.5a-F17.5f |
| M7-F04 | FE | Unread and the rest: counts on the sidebar entry and the tab bar badge, mark-read on visible, focused and at the bottom, the "n new" pill, the whole-floor confirmation dialog and its setting, removal of the old compose dialog in `screens\messages.rs`. After M7-F02. | F17.3c, F17.6a, F17.6b |
| M7-T01 | TST | Gate for M7-B01 and M7-B02: record the test count and results before; after, the same tests pass with none removed or weakened; one click-through of every screen on the demo backend (`AM_DEMO=1`) and on the real engine with the fake provider. Starts with M7-B01. | AR4, AR5 |
| M7-T02 | TST | Engine and UI tests, one or more per lettered criterion of section 5 (`am-engine\tests\chat_flow.rs`, unit tests in `am-core\chat.rs`, UI state tests on `fake_chat.rs`): posting and addressing, no wake on a post to the user, tags, threads, the `done` mirror, both kinds of question from both screens, unread and markers, restart, the torn last line, the rebuilt post, attachments, expiry, old files, reserved names, the event kinds. Follows each finished backend task. | F17.1-F17.9 |
| M7-T03 | TST | Manual run with a real CLI from PowerShell (report the quota used; keep it to one short session, the Claude weekly window was at 84 % on 2026-11-15): one Claude Code agent is sent a chat post with an image and answers in the thread; it asks one question with no card and one on a card, both answered from the thread; one `done` report appears; one whole-floor post to two agents; an app restart in the middle. Antigravity is run when its window allows; Gemini, Codex and Cursor are listed as not run. | F17.3e, F17.5a, F17.5d, F17.6c |

Order and what runs in parallel:

```
M6 review passed
   |
   +-- M7-D01 (DES) ------------------------------+
   +-- M7-B01 (BE, alone in am-app) --+-- M7-B02 (BE, any time after)
   +-- M7-B03 (BE, am-core) ----------+
   +-- M7-T01 (TST, baseline) --------+
                                      |
                              M7-B04 (BE) ---------+-- M7-B05 --+
                                      |            +-- M7-B06 --+-- M7-T02 closes -- M7-T03
                                      |            +-- M7-B07 --+
                     M7-F01 (after B01 + D01) -- M7-F02 -- M7-F03 (needs B06 shapes)
                                                        +-- M7-F04
```

- Start together: M7-D01, M7-B01, M7-B03, M7-T01. M7-B03 is in `am-core` only, so a second Backend Developer can take it while M7-B01 runs; with one developer the order is M7-B01, M7-B03.
- M7-B05, M7-B06 and M7-B07 touch different files (`router.rs`, `board.rs`, `composer.rs`) but all add to `chat.rs`: side by side with two developers who agree on the method names of section 2.12, otherwise in that order.
- The Frontend Developer starts M7-F01 when M7-B01 and M7-D01 are done, and can build M7-F02 to M7-F04 against `fake_chat.rs` while the backend tasks run (`architecture.md` section 7).
- M7-T02 follows each finished backend task; M7-T03 is last. Then Reviewer, then Documentation.
- Quota rule (`CLAUDE.md`): check the usage windows before every dispatch. Multi-step builds went badly on Antigravity for milestone 6 (god's memory, 2026-11-15); prefer Claude Sonnet 5.5 for M7-B01 and M7-B04 when its windows allow.

## 4. Mockup work for the Designer (M7-D01)

Own look, the existing tokens of `styles.css`, the composer block (`.cmp-`) of milestone 6. No user review; the Designer's defaults stand and are listed in `design\index.html` as before.

`design\chat.html` (new; data in `design\mock-chat.js`)
1. The screen: the You box and the Done reports box. Default: side by side on a wide window (You about 60 %), one box at a time with a two-part switch under 1100 px. Each box header has its name and unread count.
2. A post row: sender (name, role colour, "you" for the user), time, tag chip (`report`, `question`, `done`; none for a user post), work id as a link, markdown body (cut at 12 lines with "more"), attachment chips (name, size, Open, Show in folder; "expired").
3. A user post: recipient chips with the delivery state (`queued`, `delivered`, `failed` with reason, `cancelled`); "to the orchestrator" when no address was given; "whole floor (6)".
4. A question post: open (accent edge, "answer" button), with options as buttons (recommended one marked, several-choice variant), answered (the answer shown under it), dismissed, "answered on the card", "card removed"; the link to its card.
5. Thread pane: the first post, the replies oldest first, its composer; closed state; a row in the box with "3 replies" and the unread dot.
6. The chat composer: the milestone 6 box without the Send and Steer switch; the address chips row (agent picker with search, several chips, "Whole floor"); the hint "to the orchestrator"; chips and limits as in `composer.html`; "attaching 2 of 3"; a refusal line.
7. The whole-floor confirmation dialog: the count, the token warning, "do not ask again".
8. Done reports box: the row (agent, temp mark, time, work id, subject, body cut at 6 lines, chips), "Reply" (opens a thread), filter by agent and by work id.
9. You box filters: All, Open questions, Questions, Reports, Done, and by agent.
10. States: both boxes empty (first run, with one line of help); loading older; "n new" pill while scrolled up; a post whose agent was removed (name kept, greyed).

`design\folder-tabs.html`
1. The new "unread" badge on a tab beside the running, question and failure badges; a tab with both unread and open questions.

`design\floor.html`
1. Sidebar entry "Chat" with the two counts (You accented, Done reports muted).

`design\ask-me.html`
1. A question with no card in the list (no card title, the agent and "from the chat"); "Open in chat" on every row.

`design\agent-detail.html`
1. Messages tab: the compose dialog and its button are removed; a one-line hint points to the composer and the Chat.

`design\index.html`
1. Link to `chat.html` and the list of defaults chosen.

## 5. Acceptance criteria

Codes F17.1 to F17.7 map one to one to the bullets of Feature 17 in `CLAUDE.md`; F17.8 and F17.9 cover formats and attachment upkeep; AR4 and AR5 are the two refactors. The Tester reports pass or fail per letter. Numbers are the defaults; each is a setting.

| Code | Criterion | Milestone |
|------|-----------|-----------|
| F17.1 | One chat per floor where the user and every agent post (detail: F17.1a-F17.1c) | 7 |
| F17.2 | Posts show sender, time and text, newest at the bottom, with markdown, attachments from the composer and threads (detail: F17.2a-F17.2d) | 7 |
| F17.3 | The user addresses a post to one agent, several or the whole floor; they get it through their queue; no address goes to the orchestrator (detail: F17.3a-F17.3f) | 7 |
| F17.4 | Agents post through the file protocol; posts are tagged report, question or done and can be filtered (detail: F17.4a-F17.4f) | 7 |
| F17.5 | A question is answered in its thread, the answer reaches the agent, and it stays in step with "Ask me", which lists every open question with or without a card (detail: F17.5a-F17.5f) | 7 |
| F17.6 | Unread counts on the tab bar and the sidebar; the chat survives an app restart (detail: F17.6a-F17.6d) | 7 |
| F17.7 | Two boxes: the user's posts and posts to the user; every agent `done` report. Agent-to-agent traffic is not shown (detail: F17.7a-F17.7d) | 7 |
| F17.8 | Files written before milestone 7 load unchanged; a floor with no `chat\` folder opens with two empty boxes; the four chat event kinds are written | 7 |
| F17.9 | A post's attachment copies are kept once, reach every addressed agent, and are removed after 30 days; the user's originals are never touched | 7 |
| AR4 | The UI sends the engine's command type; `bridge::EngineCommand` and the hand mapping in `engine_backend.rs` are gone; every test that passed before passes after | 7 |
| AR5 | Provider checks run in `am-engine` and arrive as an event; `pending_top` is gone and "add to top" is a flag of `QueueAdd` | 7 |

| Code | Check |
|------|-------|
| F17.1a | A post sent from the chat composer appears at the bottom of the You box with "you", the time and the text |
| F17.1b | An agent's outbox message with `"to": "user"` (or `"inbox"`) appears in the You box within one scan (2 seconds) with the agent's name |
| F17.1c | A post belongs to one floor: it never shows in another tab, and a floor in a background tab keeps receiving posts |
| F17.2a | Posts are in time order, newest at the bottom; a box opens with the newest 100 and "load older" adds 100 |
| F17.2b | Headings, lists, quotes, fenced code, inline code, bold, italic and links are drawn; a link opens in the browser; anything else shows as plain text |
| F17.2c | A post can carry attachments by pick, drag and paste, with the milestone 6 chips and limits; the post shows a chip per attachment and "Open" opens the file |
| F17.2d | A reply joins its thread (one level deep) and the first post shows the reply count; an agent's message to `user` whose `in_reply_to` is the id of the message it got from a user post lands in that thread |
| F17.3a | A post addressed to one agent becomes one queue item of source `user` in that agent's queue and is typed only when the agent is idle; the typed text ends with the reply hint |
| F17.3b | A post addressed to several agents gives each one its own message; the post shows each recipient's delivery state |
| F17.3c | "Whole floor" asks for confirmation naming the number of agents, then reaches every agent that is not archived; cancelling the dialog sends nothing; the setting turns the dialog off |
| F17.3d | A post with no address is delivered to the orchestrator and the box says so before sending |
| F17.3e | Attachments of a post are stored once in `chat\attachments\<post id>\` and every addressed agent gets a path it can read with no permission prompt (manual: Claude Code describes an attached image) |
| F17.3f | Cancelling the message in an agent's Queue tab leaves the post and marks that recipient `cancelled`; a full queue or a removed agent marks it `failed` with the reason |
| F17.4a | A post to the user wakes no agent and types nothing into any terminal; the outbox file ends in `outbox\.sent\` |
| F17.4b | Tags: `done` is `done`; `query` and `request` are `question`; every other act is `report`; a user post has no tag chip |
| F17.4c | The You box filters by tag, by agent and by "open questions"; the Done reports box filters by agent and by work id |
| F17.4d | An agent's post with `attachments` shows the chips, with the files copied into the chat folder; a missing path or a limit puts the outbox file in `outbox\.failed\` with the reason and posts nothing |
| F17.4e | The generated `PROTOCOL.md` explains the address `user`, the tags, threads and that `done` reports are shown to the user |
| F17.4f | An agent cannot be created with or renamed to `user`, `inbox`, `all`, `broadcast`, `lead`, `orchestrator`, `app` or `chat` |
| F17.5a | A question an agent adds to a card appears once as a question post; answering it in the thread saves the answer on the card in `tasks.json`, sends it to the asking agent through its queue, and Ask me shows it answered |
| F17.5b | The same question answered on Ask me shows the answer in its thread |
| F17.5c | A card question with options is answered with the option buttons in the thread (one or several); the chosen options are saved on the card |
| F17.5d | An agent's `query` to the user is listed on Ask me with no card; the user's reply in the thread reaches that agent with `in_reply_to` set and closes the question on both screens; "Dismiss" closes it and sends nothing |
| F17.5e | A question with no card answered from Ask me appears as a reply in its thread and reaches the agent |
| F17.5f | The Ask me count and the tab's question badge equal the number of open questions of both kinds; a card question answered or removed in `tasks.json` closes in the chat at the next scan |
| F17.6a | The sidebar shows the You count and the Done reports count; the tab bar's unread badge shows the You count only, also for a tab in the background |
| F17.6b | A box is marked read only when it is on screen, the window has focus and the list is at the bottom; while scrolled up new posts stay unread and a "n new" pill appears |
| F17.6c | After an app restart the posts, threads, open questions, delivery states and unread counts are the same as before |
| F17.6d | A half-written last line in `posts.jsonl` is skipped and the rest loads; a user message in an inbox whose post is missing from the file rebuilds that post |
| F17.7a | The You box holds exactly: the user's posts, agents' posts to the user, and questions for the user |
| F17.7b | The Done reports box holds every `done` message of every agent and temp, whoever it was sent to, each once |
| F17.7c | An agent-to-agent message that is not a `done` appears in neither box (it is still on the Messages screen) |
| F17.7d | A `done` sent to the user shows in both boxes and is counted as unread once |
| F17.9 | A post's files exist once under `chat\attachments\`; each addressed agent's path is a hard link (or a copy where links are not possible); 30 days after the post the chat copy is gone, the chip reads "expired" and an `expire` line is written; the originals are unchanged |

## 6. Risks

| Risk | Effect | Handling |
|------|--------|----------|
| M7-B01 rewrites `bridge.rs`, `engine_backend.rs`, `fake.rs` and every command call site while milestone 6 work is uncommitted in the same files | Lost or tangled changes | M7-B01 starts only after the milestone 6 review; it is the only `am-app` task while it runs; converted area by area with the compiler as the check; M7-T01 compares the test results before and after |
| A whole-floor post wakes every agent | Tokens spent on one sentence; the 5-hour window fills | Confirmation dialog with the count (default on); budgets and the usage meter still pause agents; the post is a normal queued item, never a Steer |
| Agents use `to: "user"` for everything, or loop on it | A noisy You box | The breaker's `repeat` rule covers posts to the user; `PROTOCOL.md` says when to post; filters; Done reports sit in their own box |
| A question has two homes (card and chat) | The two screens disagree | One source per kind: the card for card questions, the `close` line for the rest; one engine method per kind used by both screens; M7-T02 answers each kind from each screen |
| `posts.jsonl` grows without limit and is read whole at open | Slow floor open after months | Target measured in M7-B03 (20 000 posts under 1 second); the UI pages by 100; rotation is a hardening item (milestone 9) |
| A crash between writing the inbox messages and the post line | Agents got a message the chat does not show | `chatPost` on the message rebuilds the post at open (F17.6d) |
| A crash between delivering a `done` and writing its mirror | One report missing from Done reports | The mirror is written before the outbox file moves to `.sent\`, so the file is routed again at restart; a possible double delivery is the half-delivered case already listed for M9-B01 |
| Hard links are not available on the floor's disk (exFAT, some network drives) | Extra disk use | Falls back to a copy per recipient (the milestone 6 behaviour) |
| An agent edits an attached file through its hard link | The chat's copy changes too | Accepted in version 1 and stated in `PROTOCOL.md` ("attachments are read-only for you") |
| The Iced `markdown` widget does not take the theme tokens or wraps badly in a narrow box | Posts look wrong | Fallback named in section 2.10: extend `screens\md.rs`; decided inside M7-F02 in the first day |
| A floor already has an agent named `inbox`, `user` or `all` | Messages to it now go to the chat | The reserved meaning wins, a warning is logged at floor open, the agent can be renamed |
| A removed or archived agent has an open question | It can never be answered | The post shows the agent as gone; "Dismiss" closes it; a card question goes to `lead` as today (`AskView.agent` rule) |
| The Claude weekly window is at 84 % (2026-11-15) | Milestone 7 stops half way | Quota checked before each dispatch; progress files per task; M7-T03 kept to one short session |

## 7. What is not in milestone 7

- Slack or any outside transport of the chat (not in version 1; R7.8 stands for later).
- Voice in the chat composer (milestone 10, with F16.8).
- Editing or deleting a post, reactions, mentions inside the text, search across the chat text.
- Pictures drawn inside a post; a Windows notification for a new question.
- Removing the view-type mirrors of `model.rs` and shrinking `fake.rs` (architecture review item 7, milestone 9).

## 8. Open questions (none blocks; the default is built)

| # | Question | Default built |
|---|----------|---------------|
| O1 | Two boxes side by side, or one at a time? | Side by side on a wide window, a switch under 1100 px (Designer may change it) |
| O2 | May a chat post be a Steer? | No. A chat post is always delivered when idle; Steer stays under the agent's terminal |
| O3 | Does "Whole floor" include temps? | Yes, the same recipients as `broadcast`: every agent that is not archived |
| O4 | Do unread Done reports raise the tab bar badge? | No. The tab badge counts the You box only; the sidebar shows both numbers |
| O5 | Should an agent's `inform` to the orchestrator (a progress report, not a `done`) show in Done reports? | No. Only act `done`, as the user decided |
| O6 | Is the orchestrator told when another agent posts to the user? | No. It reads the outcome when the user answers or through the board |
| O7 | How long are a post's attachment copies kept? | 30 days (`chatAttachmentDays`); the post itself is kept for ever |
| O8 | May the user edit or delete a post? | No in version 1; a queued delivery can be cancelled in the Queue tab |
| O9 | Pictures drawn inside the chat? | No in version 1: a chip with Open and Show in folder |
| O10 | May a question with no card carry options? | No. Options need a card (Feature 5) |
| O11 | Does the floor-wide Messages screen stay? | Yes, unchanged: it is where agent-to-agent traffic is read |
| O12 | A Windows notification when a question arrives and the app is in the background? | Not in milestone 7; a candidate for hardening |

## 9. Pointers for `plan.md` and `CLAUDE.md` (for god to merge)

- `plan.md` 2.2: add module row `chat` ("Milestone 7, a struct owned by `Floor`: posts, threads, read markers, questions with no card; `plan-m7.md`").
- `plan.md` 2.3: add screen "Chat: the two boxes, threads, the chat composer", mockup `chat.html`, milestone 7.
- `plan.md` 2.4: add `chat\posts.jsonl`, `chat\state.json`, `chat\attachments\<post id>\`; `chat\` to the list of files only the app writes.
- `plan.md` 2.5: `chatPost` on a message; the address `user` (alias `inbox`) in the `to` values; the reserved names.
- `plan.md` 3.9 event log: group "chat" with `chat-post`, `chat-answer`, `chat-close`, `chat-refused`.
- `plan.md` section 4, row 7: "planned in `plan-m7.md`"; section 5 "Milestone 7": replace the stub with a pointer to sections 3 and 4 of this file; section 6: add F17.1 to F17.9, AR4, AR5 from section 5; section 7: the rows of section 6 here; section 8: the hand-off below.
- `CLAUDE.md` Specs: "Milestone 7 plan: `app\docs\plan-m7.md`"; drop milestone 7 from "still to be planned".

Hand-off (no user review gate):
- Designer: M7-D01 (section 4).
- Backend Developer: M7-B01 first, after the milestone 6 review; M7-B03 beside it; then M7-B04; then M7-B05, M7-B06, M7-B07; M7-B02 any time after M7-B01.
- Frontend Developer: M7-F01 after M7-B01 and M7-D01; then M7-F02, M7-F03, M7-F04.
- Tester: M7-T01 with M7-B01; M7-T02 behind each backend task; M7-T03 last.
