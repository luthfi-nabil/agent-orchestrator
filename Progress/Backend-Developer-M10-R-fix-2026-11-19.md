# Backend Developer (M10 fixes): M10-R1, R3, R4, R7, close on a helper thread (2026-11-19)

Crates touched: `am-media`, `am-engine` only. Never committed.

## Done
- **M10-R1** `am-media/src/video.rs`: the callback body moved to `Cap::take_frame`; an `Err` now goes through `report_frame_failure` (sends `VideoEvent::Error`, sets `closed`), then `finalize()` and `control.stop()`. `VideoRecorder` has a `Drop` (stops the watchdog, stops and finalizes a capture that is still running). Test: `a_frame_error_is_sent_and_marks_the_capture_closed`.
- **M10-R3** `am-engine/src/meeting_notes.rs`: `tasks.json` bytes are saved before the notes temp starts (`NotesRun.tasks_snap`); `notes_temp_ended` puts the file back when it differs and logs `tasks_restored`. Trade-off: a legitimate edit by another agent or the user to `tasks.json` during the notes run (up to 20 min) is also reverted. Test: `tasks_json_is_put_back_when_the_notes_temp_changed_it`.
- **M10-R7** `am-engine/src/meeting_files.rs`: `repair` keeps the last piece when it has a top-level `moov` box (`mp4_is_finished`). Test: `a_finished_last_piece_is_kept_by_the_repair`.
- **`Meetings::close`** (`meeting.rs`): recorders are stopped on thread `am-close-recording`; `meeting.json` is saved first (state `transcribing`) and again by the thread with the recorders' result (`settle_on_close`, `apply_finished_file`). Tests: `close_tests`.

## Not done
- **M10-R4**: the defect is only in `am-app` (the backend removes the floor before `Finishing` is polled). Needed patch in `EngineBackend::close_floor` (`engine_backend.rs`): if `self.media.rec` is `Some((f, _))` with `f == floor`, set it to `None`, clear `rec_source`, push the `Recording(None)` media event. Left for the am-app agent (scope rule); backlog row updated.
