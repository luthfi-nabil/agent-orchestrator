# Backend Developer M10 fix 2026-11-18

- M10-1 done: am-engine vulkan/cuda now enable whisper; am-app gets whisper/vulkan/cuda forwarding; test gpu_features_enable_the_whisper_backend (cfg vulkan/cuda).
- M10-2 done: bridge emits Data after Settings/Models too (until loaded); apply_media keeps levels+refusal; test data_arrives_in_the_engines_real_refresh_order.
- M10-3 done: NOTES_PAIRS label<->(provider,model) in engine_backend/media.rs; test notes_agent_picker_round_trips_every_entry.
- M10-4 done: MeetingDetail::play_file (video-001.mp4 / audio.wav); test play_recording_names_a_real_file.
- M10-5 done: Floor::notes_stop wired in meeting_command; test stop_writing_notes_tears_the_temp_down_and_fails_the_step (am-engine/tests/meeting_notes.rs).
- M10-6 done: PassTicket.vad is a VadMaker run by the cutting thread; voice_stop/cancel, test_off stop and source enumeration run on helper threads (VoicePrep, SourcesJob). Tests: start_pass_leaves_the_voice_detector_to_the_cutting_thread, refresh_lists_the_sources_off_the_calling_thread, stopping_a_voice_input_does_not_stall_the_engine_thread. Left: Meetings::close sync stop (not changed).
