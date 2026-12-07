# Backend Developer (worker-m7-backend), milestone 7, 2026-11-16

Card AMN-24. Tasks from `app\docs\plan-m7.md`.

## M7-B03 formats in am-core: DONE
- New `am-core\src\chat.rs`: `Post`, `Line` (post, close, expire), `Tag::for_act`, `ChatBox`, `ChatStore` (load that skips a torn line, append, thread rule, paging, read markers, unread counts), reserved names.
- `message.rs`: `chatPost`. `layout.rs`: `chat_dir`, `chat_posts`, `chat_state`, `chat_attachments`. `settings.rs`: `chatAttachmentDays` 30, `chatConfirmFloorPost` true. `eventlog.rs`: `chat-post`, `chat-answer`, `chat-close`, `chat-refused`. `registry.rs`: reserved names refused (the old "Lead gives lead-2" test now expects a refusal).
- Tests: am-core 151 lib + 22 + 1 pass (17 new in chat.rs, 20 000 posts load < 1 s).

## M7-B01 one command type: IN PROGRESS
- Engine: `QueueAdd` gained `top` (composer.rs, floor.rs, api.rs, tests).
- am-app: `bridge::EngineCommand` is now `pub use am_engine::EngineCommand`; new `cmd.rs` builds engine commands from UI types; `Backend` gained `term_input`, `term_resize`, `watch_terminal`, `read_log`, `read_fleet`; `pending_top` and the `send` mapping deleted; `fake.rs` matches on the engine command.

## Update: stopped at 95% (Claude 5-hour window), 2026-11-16
- M7-B01 code is finished and compiles; `cargo test -p am-app -- --test-threads=1` passes (96 tests). Target dir: `D:\Koding\AgentMonitor\app\target-m7be`.
- Not yet done:
  1. Run `cargo test -p am-engine -- --test-threads=1` (the `top` field was added to `QueueAdd`; only `cargo check --tests --examples` was run).
  2. Update `app\docs\architecture.md` (the boundary in section 1, the rows of section 4, step 5 of section 7, the first two lines of section 9).
  3. Update the module comment in `fake.rs`, which still mentions the old command type.
  4. M7-B02 (move provider PATH and login checks into `am-engine\provider_login.rs`) and M7-B04 (the chat in the engine) were not started.
- Other notes:
  - `EngineCommand::SendUserMessage` is still there; M7-B04 removes it.
  - The event-log filter group "chat" (UI, `screens\eventlog.rs`) is a Frontend task.
  - The `chat.rs` store in am-core is ready to use for B04.

## Update 2 (worker-m7-backend-4, temp, 2026-11-16)
- M7-B04 DONE in `am-engine`: new `chat.rs` (`Chat` on `Floor`); `EngineCommand::ChatPost/ChatClose/ChatMarkRead/ChatLoad/ChatLoadThread`; `EngineEvent::Chat(ChatEvent)`, `PostView`, `ChatUnread`, `FloorView.chat_unread`; `SendUserMessage` removed (router, floor, tests, examples). Crash rebuild of a post from a message with `chatPost`; wake text gets a `reply:` hint (am-core `render_for_wake`).
- M7-B05 DONE: router takes `to: "user"|"inbox"` (post, no wake, thread from `in_reply_to`, temp `done` still tears down); `done` mirrored once before the outbox file is filed.
- M7-B06 DONE: `chat_sync_asks` after each board scan; one answer path `answer_ask_full` (Ask me and thread); reply post added by `chat_card_answered`; chat questions without a card close on the first reply or `ChatClose`; `AskView.source/post`; Ask me list includes chat questions; question state `Open/Answered/Dismissed/CardRemoved`.
- M7-B07 DONE: attachments copy job `Job::Chat` into `chat\attachments\<post id>\`, hard link per agent (copy fallback), agent posts with attachments, 30 day sweep with `expire` line.
- Tests: `am-engine\tests\chat_flow.rs` 22 pass.
- Still to do: PROTOCOL.md part, am-app compile fixes, M7-B02, architecture.md + fake.rs comment, full test run.

## Update 3 (worker-m7-backend-4)
- M7-B02 DONE: `am-engine\provider_login.rs` gained `check_install_login`, `find_on_path`, `run_shell`, `tool_checks` (+4 tests); `engine_backend.rs` only maps the result; it no longer imports from `fake.rs`. Not done: a result as an engine event (the check is a plain function run on the app's check threads; the floor already has `LoginChecked` for `TestLogin`).
- PROTOCOL.md part "Talking to the user" added (`protocol.rs`).
- `architecture.md` (section 1 boundary, section 2 diagram, section 7 step 5, section 9 debt) and `fake.rs` module comment updated.
- am-app: `SendUserMessage` call sites moved to `ChatPost` (engine_backend tests, fake.rs). Remaining `am-app` compile errors are the Frontend's in-flight chat work (`chat_send`, `EngineEvent::Chat` in tick.rs, borrow in `chat.rs`).
- Full `am-core` + `am-engine` test run in progress.

## Update 4: backend M7 finished (worker-m7-backend-4)
- `cargo test -p am-core -p am-engine -- --test-threads=1` (target-m7be): am-core 151+22+1 pass; am-engine all suites pass (lib 123, chat_flow 22, others), 0 failed.
- `am-app` tests could not be run: the crate does not compile because of the Frontend's in-flight work (missing `screens\automations.rs` and `connections.rs`, `ask.rs` type error, `chat_send`, `EngineEvent::Chat` arm in `tick.rs`). My am-app edits (SendUserMessage to ChatPost in `engine_backend.rs` tests and `fake.rs`, B02 mapping) compile on their own.
- Frontend must wire: `EngineEvent::Chat(ChatEvent)` (Page, Thread, Post, Unread, Refused, CopyFailed); `FloorView.chat_unread`; `AskView.source` (Card or Chat) and `.post`; commands `ChatPost{to,text,attachments,in_reply_to,chosen}`, `ChatClose`, `ChatMarkRead`, `ChatLoad`, `ChatLoadThread`; `PostView.question` (Open, Answered, Dismissed, CardRemoved), `.deliveries`, `.ask` (options for buttons), `.expired` (per post, not per chip).
