B08 notes, B09 voice input and B10 build/docs are built in am-core and am-engine; am-app untouched. Tests: meeting_notes 4 + voice_flow 5 + 3 unit tests, all pass; the full run (am-core, am-media, am-engine, default build, --test-threads=1, --no-fail-fast) is 738 passed, 1 failed: queue_flow::agent_messages_in_a_row_become_one_item_and_cancel_files_them (passes alone 8/8, code not touched; flaky in the full run). clippy -D warnings and fmt clean for am-core, am-engine, am-media and am-engine --no-default-features; meeting_off passes. Progress: Progress/Backend-Developer-M10-2026-11-18.md. Claude 5h window ended at 92%.

NEW COMMANDS (EngineCommand, api.rs):
- MeetingNotes { id } : 'Write notes' / 'Write notes again' (needs transcript.md; state Done, or Failed at step notes)
- MeetingCreateCard { id, index } : makes proposal `index` a todo card; refused with 'already created' the 2nd time
- VoiceStart { target: String } / VoiceStop / VoiceCancel

NEW EVENTS:
- EngineEvent::Voice(VoiceEvent), sent with the floor id of the composer that asked. VoiceEvent = Recording { level: u8, seconds: u32 } (first one seconds 0 = mic open, then 4 a second) | Loading | Text { target, text, audio: PathBuf, size: u64, seconds: u32, langs: String } | Nothing { seconds } | Failed { reason }. Same five variants and field types as am-app voice.rs VoiceEvent. VoiceCancel sends nothing; a hold under 0.3 s sends Nothing. Auto-stop at media.json voiceMaxSeconds (120) just goes on to Loading/Text.
- MeetingWait::Paused { reason } (new variant, in MeetingDetail.wait): the notes wait because the orchestrator is paused (budget, limit, breaker).
- Existing MeetingEvent::State / Detail carry the notes step: MeetingState::WritingNotes, file.notes {wanted,temp,state,provider,model}, file.proposals [{index,title,card}], detail.notes_md. The UI reads the full proposal (detail, assignee, priority, at) and the hint with am_core::meeting::read_proposed_cards(notes_md); sections with am_core::meeting::section_text; failed notes: state Failed + failed_step Notes + error text.
- Chat: after good notes one post from sender 'app' (name 'Agent Monitor') to user, tag report, subject 'Notes for <title> are ready', work = 'meeting:<id>' (UI makes the link). The temp's done shows in Done reports as usual.
- Log kinds used: meeting-notes (started / proposals), meeting-card, meeting-failed (step notes), voice-input {seconds, chars, language, ms} (no words).

OTHER: MediaSettings notesProvider/notesModel are now used. Voice draft is %TEMP%\AgentMonitor\drafts\voice-<time>.wav; am_core::attachment::kind_of_file returns Audio for voice-*.wav, so the composer copy job makes it an audio attachment left out of the prompt lines. Notes card extra fields on tasks.json card: detail, meeting, meetingAt. MediaConfig::notes_limit is a test hook (default 20 min). spawner.rs: a temp with parent 'user' takes the orchestrator's permission mode; remove_temp calls notes_temp_ended.

NOT RUN: notes on a budget-paused floor (code path only), real notes temp on a real CLI, voice with the real model and microphone, shortcut/focus rules (UI), real voice delay F16.8c (M10-T02).
