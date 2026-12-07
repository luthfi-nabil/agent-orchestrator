# Backend Developer, milestone 7 fixes (AMN-24), 2026-11-17

Agent: worker-m7-fix (temp). Source: `docs/review-m7.md` must-fix M7-1..M7-5.

## Done (all five, tests green)
- M7-1 breaker: ping-pong skips a post to `user`/`inbox` (`am-core/src/breaker.rs`); test `posts_to_the_user_never_trip_ping_pong`.
- M7-2 false failed chip: `send_answer` returns the (agent, message id); `chat_card_answered` records it as the reply post's delivery (`am-engine/src/board.rs`, `chat_asks.rs`); assertion added to `answering_a_card_question_from_the_thread...`.
- M7-3 read marker: UI sends `ChatMarkRead` up to the newest reply of the open thread (`am-app/src/chat.rs` `open_thread_last_id`, `app/update/chat.rs` `chat_mark_visible`); engine test `marking_read_up_to_a_thread_reply_clears_the_unread_count`; UI test `the_open_thread_reply_is_newer_than_every_row`.
- M7-5 open: `open` crate (`open::that_detached`), no `cmd /C`; `open_path_with` + tests; links only http/https/mailto.
- M7-4 markdown: `screens/md.rs` inline spans (bold, italic, code, links) drawn with `rich_text`; `Message::OpenLink`; tests in md.rs.

## In flight
- Nothing. Full suite: 38 suites ok (one PTY timing flake in `floors` passed alone and on rerun); clippy -D warnings and fmt clean.
- am-engine did not compile at one point: untracked `am-engine/src/approval.rs` (not mine, milestone 8 work) reads private `BoardState.last_raw`.

## Next
Run the full suite with `CARGO_TARGET_DIR=target-fix`, write the Fixes section, append backlog, send done to god.
