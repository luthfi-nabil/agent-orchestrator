# Frontend Developer M10, 2026-11-18 (AMN-26)
M10-F03 (recbar.rs, tab mark, close questions) and M10-F04 (meeting.rs page, fake_meeting.rs) were already built 2026-11-17 (see that day's file). Today: verified and formatted.
- cargo test -p am-app -- --test-threads=1: 258 passed, 0 failed.
- cargo clippy -p am-app --all-targets -D warnings: clean.
- cargo fmt: my files formatted. Remaining diffs only in F05 files (voice.rs, app/update/voice.rs, screens/composer.rs) and shared screens/mod.rs, app/view.rs (F05 edits), left to avoid clashing.
- Left: engine_backend mapping waits for engine shapes; no pixel check vs mockup.

## M10-F05 voice in the composer (finished)
- voice.rs, app/update/voice.rs, screens/composer.rs (mic button, voice line), screens/chat.rs (Chat box), key listener (KeyUp, Ptt down in box + RawKey), Esc, focus loss were already in place; checked against F16.8a-h, no gaps found. Fixed a stale comment in chat_map.rs (audio chip).
- Added 10 tests in app/update/voice.rs: shortcut down/up, text at cursor + audio chip not sent, chip removal deletes file keeps text, hold < 0.3 s, click latch, long mouse hold, Esc and focus loss, 2-minute cap, silence, no model / meeting off.
- cargo test -p am-app (--test-threads=1): 268 passed. clippy -D warnings clean. cargo fmt clean (all am-app).
- Not covered (needs hardware/real engine): F16.8c timing, real WAV in floor attachments (F16.8e, B09), real focus-loss on Windows.

## M10 wire to the real engine (worker-m10-frontend-5, 2026-11-18)
Done: am-app compiles again and the M10 screens run on the real engine.
- New `crates/am-app/src/engine_backend/media.rs` (`MediaBridge`, pure mapping) + `media_tests.rs` (25 tests). `engine_backend.rs` holds one bridge; `poll` routes `EngineEvent::Media` (empty floor id, app wide), `Meeting` (per floor), `Voice`, and reads `FloorView.meeting` on every Floor event for the red bar and tab mark.
- Every `MediaCmd` maps to an `EngineCommand` (Read/RefreshSources→MediaSources, Set→MediaSet over the engine's last settings, Model*, Test, Meeting*, Notes, CreateCard, Voice*). MeetingStart always sends `Assist::After` (Realtime is M11).
- `Backend::media_available()` = `cfg!(feature = "media")`; new am-app feature `media` (default on) forwards to `am-engine/media`; am-engine dependency is `default-features = false`.
- Bridge joins parts: `Data` is sent once settings+sources+models are known and again with each Sources event (it carries free space); transcript pages accumulate (engine pages by segment, UI by line, so the bridge uses its own segment count); mutes are merged into the lines in time order; a state change re-asks MeetingList and the open page.
- fake_media.rs untouched; AM_DEMO=1 starts.
Checks: cargo build ok; cargo test -p am-app -- --test-threads=1: 293 passed; clippy --all-targets -D warnings clean; fmt clean.
Gaps (engine side, not edited): MeetingRow (list) has no notes_wanted, size, deleted or card counts (list shows 0 GB / no cards until the page opens); no video memory in MediaEvent::Gpu (UI shows 0 GB); no time the notes temp ran (notes_secs 0); MeetingHint::DeviceLost does not name the new device ("the Windows default" shown); the red bar shows only Recording/Finishing, later steps show on the Meetings page.
