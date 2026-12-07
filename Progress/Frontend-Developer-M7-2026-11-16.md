# Frontend Developer (worker-m7-frontend), milestone 7, 2026-11-16

Card AMN-24. Tasks M7-F01 to M7-F04 (`app\docs\plan-m7.md`). Build folder `target-m7fe`.

Design: the UI owns its chat rows (`am-app\src\chat.rs`: `PostRow`, `ChatNote`, `ChatFloor`, `ChatMsg`); engine_backend and fake_chat build them, so the screens do not depend on the shape of `am_engine::PostView` (not in api.rs yet when started; asked worker-m7-backend-4 to land the types).

## Log
- [x] `composer.rs`: `Target` (Agent / Chat / Thread), `Draft.to`, `Draft.picker`, `ComposerMsg::ToggleTo/Picker`; `update_composer_for(key, msg)`.
- [x] `chat.rs`: state, filters, pages, threads, unread helpers, tests.
- [x] chat_map.rs, fake_chat.rs (+ fake.rs wiring), model: FloorSnapshot.chat_unread, AskItem.chat/post, bridge EngineEvent::Chat, engine_backend arm. Not yet compiled (engine crate mid-edit by backend-4).
- [x] screens/chat.rs written (not compiled yet)
- [x] M7-F01/F02 core: `screens/chat.rs` (two boxes, post rows, filters, paging, pill, thread pane, composer in chat mode with address chips + picker, whole-floor dialog), `app/update/chat.rs`, `Screen::Chat`, sidebar entry with You/Done counts, tab badge `✉ n`, window focus marks read, tick wiring, engine event mapping (`chat_map.rs`). `cargo test -p am-app` (target-m7fe) 119 passed.
- Engine compiled in this state; `EngineEvent::Automations/WebhookSecret` arms added as no-ops in engine_backend (M8 frontend wires them).
## To do
- [ ] M7-F03: Ask me lists chat questions + "Open in chat"; card link on question; answer on Ask me for chat questions via ChatPost.
- [ ] M7-F04: remove old compose dialog remnants in messages.rs/OpenCompose; event-log filter group "chat"; `SetChatConfirmFloor` command + `chat_confirm` from FloorView when backend adds them.
- [ ] Run the app (AM_DEMO=1) and click through; tests for Ask me.
- [x] F03/F04 parts: Ask me chat questions (key chat:<post>, 'from the chat', Open in chat, Dismiss, no quick replies, answer = ChatPost reply), Messages-tab hint, event-log 'chat' group, fake demo no-card question + ask sync. Blocked on compile by M8 frontend work in the shared tree (screens/automations.rs missing); waiting.
