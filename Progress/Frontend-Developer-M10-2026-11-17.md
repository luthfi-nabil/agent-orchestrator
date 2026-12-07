# Frontend Developer, milestone 10, 2026-11-17 (card AMN-26)

## M10-F01 Recording and speech settings screen: done (against fake_media.rs)
- `screens/media.rs`: every row of plan-m10.md 2.9 in seven panels (speech with model list + download progress/cancel/continue/check failed/delete/"use a file", graphics card line, language + mixed-speech note, hint words; video; sound with level test; notes; voice input with a key-capture shortcut box; storage; recording notice). Changes save at once (`MediaMsg` -> one `MediaCmd::Set`). Sidebar entry "Recording and speech" (app-wide, works before a floor exists).
- Without the `media` feature (`Backend::media_available() == false`, the default) the screen says "Recording is not part of this build" (F18.10c).

## M10-F02 Meetings screen and start dialog: done (against fake_media.rs)
- `screens/meetings.rs`: list (date, title, length, recorded, state chip, notes, cards, size), empty state, Start/Stop button, refusal callout, start dialog: title + folder preview, mode cards, source list (last used first, refresh), After finished / Realtime (disabled, "milestone 11"), notes tick with the "text goes to the agent's provider" line, devices with meters, size estimate + free space, first-use notice, refusals (another recording names the tab, under 500 MB, no microphone, no source) and warnings (under 2 h of room, model not downloaded).
- Sidebar entry "Meetings" with the running clock.

## Wiring
- `media.rs` (UI view types, pure start checks, size estimates, messages, `MediaCmd`/`MediaEvent`), `fake_media.rs` (demo data; `AM_DEMO_MEDIA=first|mixed`, `AM_DEMO_GPU=bad|none` show the other states), `app/update/media.rs`, `Backend::media_cmd` / `media_available` (defaults: no-op / false), `EngineEvent::Media`, `Screen::Meetings` / `Screen::Media`, `AM_VIEW=meetings|media`.
- Key listener: keys no other handler took go to `MediaMsg::RawKey` (used only while the shortcut box listens; Esc cancels).
- Touched outside my files: `chat_map.rs`, `composer_map.rs` (new `AttachmentKind::Audio` read as a file until M10-F05).

## Tests
`CARGO_TARGET_DIR=target-m10fe cargo test -p am-app -j 4 -- --test-threads=1`: 234 passed, 0 failed (25 new: start gate, folder preview, sizes, shortcut capture, steppers, device labels, demo download/cancel/continue, one recording at a time, every screen state draws). `AM_DEMO=1 AM_VIEW=meetings` starts and stays up.

## Left (not in F01/F02)
- `engine_backend.rs` mapping (`media_cmd` -> engine commands, events -> `MediaEvent`) waits for the engine shapes in `am-engine/api.rs`; until then the real backend answers "not part of this build".
- F03 recording bar and tab mark, F04 one meeting page (row click does nothing yet), F05 voice button/chip.
- No visual check against the mockup pixel by pixel (built from the HTML, not screenshot-compared).

## M10-F03 Recording bar and marks: done (against fake_media.rs)
- `screens/recbar.rs`: red bar under the tab bar on every screen and tab (blinking dot, REC, title, what is recorded, "in tab X" + "Go to the meeting" when it runs in another tab, clock, You/Others meters, hint chip, mute, stop); the bar leaves when `MediaData::recording` is `None`.
- `RecInfo` now carries floor, mode, source, hint (`RecHint`: NoMic, NoSystem, VideoStopped, Disk, Device, Max); `MediaCmd::MeetingMute`. Mute and stop go to the floor that records, not the front one.
- Tab mark `● REC 21:07` on the recording tab (tab grows 96 px). Closing that tab asks (Keep recording / Stop recording and close); the window close button asks too (`exit_on_close_request(false)` + `close_requests`), "Stop and quit" exits once the recording is gone.
- Demo: `AM_DEMO_REC_HINT=nomic|nosys|video|disk|device|max`.
- Tests: 3 new (bar only while recording, mark/hint words, mute + quit question). media tests 27 green.

## M10-F04 One meeting page: done (against fake_media.rs)
- `meeting.rs` (view types: `MeetingDetail`, `TrLine`, `Proposal`, `Wait`, steps, pure rules), `screens/meeting.rs` (page), `app/update/meeting.rs` (messages), `fake_meeting.rs` (demo data). A list row opens the page; "← Meetings" goes back.
- Steps row + the panel of every state: recording, saving, transcribing with progress and Stop, waiting for the model, writing notes (and the paused-floor wait), failed record/transcribe (with "Transcribe again" + model pick)/notes ("Write notes again"), interrupted (Repair, Open folder, Delete…), done without notes. Tabs Summary / Transcript / Notes as in the mockup; summary, decisions, action items drawn with `md.rs`; transcript with times, speaker colours, language only when it changes, muted lines, "Load N more lines" paging (200); "said at" link jumps to the transcript line.
- Proposed cards: "Create card" sends once (a second click is not possible, F18.7c); the created key shows as a link to the board (`Screen::Board`); "Cards created" is added to the notes text when missing. Open folder / notes / transcript / play use `open::that` (demo only says what it would open).
- Delete: two questions (what, then sure) for recording-only and everything; Esc cancels.
- New commands/events: `MediaCmd::MeetingOpen/More/Transcribe/Notes/StopStep/CreateCard/Repair/Delete`, `MediaEvent::Detail`. Shapes follow plan 2.13 and `am-core/meeting.rs` (`MeetingFile`, `Segment`, `Proposal`, `ProposedCard`).
- Fix found by test: DeleteGo cleared the first question without sending; now only the second answer acts.
- Tests: 15 new in `app/update/meeting.rs` (tabs, create-once, failed notes, model pick, two-step delete, jump, paging, running step to done, stop step, notes off, deleted recording, every state draws). Whole crate: 255 passed.
- Demo: `AM_DEMO_MEDIA=mixed AM_VIEW=meetings`; `AM_DEMO_NOTES_PAUSED=1` shows the paused panel.
