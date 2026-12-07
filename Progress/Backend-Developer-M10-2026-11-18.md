# Backend Developer, milestone 10 (AMN-26), 2026-11-18 (temp worker-m10-backend-2)

Job: M10-B03 sound, M10-B04 picture, M10-B05 speech in `crates/am-media`, in that order.

## Setup
- `crates/am-media` is a workspace member; the vendored `whisper-rs-sys` patch moved to the root `Cargo.toml`. The crate's own `[workspace]` and `Cargo.lock` are gone.
- Cargo features: `whisper` (whisper.cpp), `vulkan` and `cuda` (both imply `whisper`). Default: none, so `cargo build/test --workspace` never builds whisper.cpp.
- No `rubato`: the 48 kHz to 16 kHz conversion is an in-house windowed-sinc resampler (`resample.rs`, tested). The rubato 5 API needs `audioadapter` buffers and gave nothing the in-house one lacks.
- Non-media tests: `CARGO_TARGET_DIR=D:\t\am2`, `-j 2`, MSYS2 first in PATH.

## M10-B03 sound: built, 23 tests pass
`devices`, `resample`, `wav` (append, flush every 2 s, repair), `mix` (wall clock master, silence fill, drift drop, levels, tap pieces, silent hint, gap marks), `capture` (cpal microphone and loopback, 2 s retry, `FileSource`), `audio` (`AudioRecorder`: mixer thread, `audio.wav` 16 kHz stereo left=you right=others, 48 kHz video lane, tap, mute marks).

## M10-B04 picture: built
`screen` (display and window lists, minimized flag), `video` (`fit_size`, `bitrate`, `PieceClock`, `AudioRouter`, `Watchdog`, `VideoRecorder` on windows-capture). Piece switch: next encoder built 15 s ahead on its own thread, old encoder finished on another; audio at a switch is routed by position so the old piece gets its last sound.

## M10-B05 speech: built
`model` (5 models + voice model with sizes and SHA-256 read from Hugging Face headers 2026-11-18), `download` (Range resume, cancel, size + checksum, `.part`), `chunker` (`VoiceDetector`, `EnergyVad`, pieces of at most 28 s plus padding), `cleanup` (no-speech, repeats, echo), `speech` (`Speech` worker, priority Voice > Live > Final, idle unload, card switch, language choice with Malay -> Indonesian, hint builder), `whisper_backend` (feature `whisper`: `WhisperBackend`, `SileroVad`, `gpu_devices`).

## Checks
- `cargo test -p am-media -p am-core -p am-engine --no-fail-fast -- --test-threads=1`: all green (am-media 70 + 1 ignored network test).
- Same am-media tests with `--features vulkan --release` (whisper.cpp built, 9m45s): 70 pass.
- clippy `-D warnings` clean for am-core, am-engine, am-media (also with `--features vulkan`); `cargo fmt` clean. Fixed 4 clippy items in am-core test code (B02).
- Hand run `examples/record_smoke.rs` on this PC (default headset devices, 2560x1440 display to 720p, 5 s pieces): audio.wav 8.29 s no gaps; 2 pieces H.264 1280x720 + AAC; piece switch with no error. Found and fixed: cpal reports an Xrun right after a Bluetooth stream opens; it was treated as device loss (reopen every 2 s). Now only DeviceNotAvailable, HostUnavailable, StreamInvalidated, BackendError count as lost.
- Piece 1 video 5.53 s vs sound 5.03 s: the last 0.5 s of sound is shorter than the picture (audio lag). Not fixed; see report.

## NOT RUN (hardware or time)
F18.1a playback check of a chosen window; F18.1d 60 min drift; F18.4d speed with the real model through `Speech` (spike measured x29); F18.4f word error rates; F18.4c with network unplugged (code-level test only: only `download.rs` uses the network); window-minimized watchdog on a real window; headset unplug.

---

# M10-B06 engine recording and M10-B07 final pass (temp worker-m10-backend-3, 2026-11-18)

## Built (am-core, am-media, am-engine; nothing in am-app)
- `am-engine` Cargo feature `media` (default on) brings in am-media; `whisper` and `vulkan` pass through. Off: `meeting_off.rs` refuses every meeting command with "built without recording" (F18.10c).
- `media.rs` (app-wide service, `MediaHandle` in `EngineConfig::media`, the engine makes one when it is `None`): the one recording slot (`claim`, `set_phase`, `release`; the refusal names the tab), `media.json` settings, model store (download thread, cancel, delete, "use a file I have", user files never deleted), speech worker made on first use and configured on a change of model or card, the level test, device and window lists, free space (`GetDiskFreeSpaceExW`). News goes to an outbox the engine loop sends with an empty floor id; log lines go to the floor that asked. Test hooks in `MediaConfig`: file sources, fake backend, fake free space, short check interval.
- `meeting.rs` (`Meetings`, one per floor, owned by `Floor::meetings`; the floor side is `impl Floor` at the end of the file): start checks (devices, picture source, 500 MB, one recording per app, Realtime refused until M11), folder `meetings\<date>_<slug>`, `meeting.json` at every change, git exclude, recorders, 4 Hz levels, hints, mute, 30 s free-space and longest-time check, stop on a helper thread (sound before video, so the last piece keeps its sound), video ended early (`NoPicture`, `Closed`, `Error`: video stopped on its own thread, sound goes on), `interrupted` at floor open, `MeetingRepair`, list, open (page of 200 lines), delete (recording or all, id checked), close of a tab saves the recording and the next open transcribes it.
- `meeting_pass.rs` (B07, helper thread, nothing blocks the engine): `audio.wav` read in 10 minute blocks and by piece, both tracks cut by `Chunker`, 3 pieces kept in the worker's queue (priority Final), progress, cancel, repeats dropped per track, echo dropped from `you` (80 % of words, overlapping in time), merge by time, `seq` from 0. A silent file sends nothing to the model.
- `meeting_files.rs`: id check, detail page, `transcript.jsonl` in one step then `transcript.md` and parts (stale parts removed), delete, repair (last video piece given up and renamed `.part`).
- Waiting for the model: a pass whose model is not on disk keeps the meeting `transcribing` with `MeetingDetail::wait`; it starts by itself when the model file is whole (download or chosen file).
- Other changes: `am-core` `MeetingFile::stop_reason` (disk or longest time), `MeetingLayout::at`; `am-media` `wav::WavBlocks` (streaming reader); `git::exclude_meetings`; `api/media.rs` (views and events).

## Checks (default build, no whisper)
- `cargo test -p am-core -p am-media -p am-engine --lib --tests -- --test-threads=1`: 726 passed, 1 failed in the full run (`guardrails_extra::f8_5`, a PTY test of milestone 5 that timed out waiting for a budget pause; passed alone and in its whole file on rerun, 6 of 6). `meeting_off` 1 of 1 with `--no-default-features`.
- `cargo check -p am-engine --features vulkan -j 1` (Whisper path, `D:	m`): finished, 10 min 27 s. The real model was not run through the engine.
- New tests: `meeting_pass` 8, `meeting_files` 5, `media` 8 (unit); `tests/meeting_flow.rs` 9 (flow with `FileSource` and a fake speech backend); `tests/meeting_off.rs` 1 (`--no-default-features`).
- clippy `-D warnings` (`--lib --tests`) clean for am-core, am-engine, am-media; also `am-engine --no-default-features`. `cargo fmt` clean.

## Criteria
Tested without hardware: F18.1e, F18.2a (model chosen, named in `meeting.json`), F18.3b, F18.4g (flow with a short silence; 90 s silence in the pass unit test), F18.5a to F18.5c, F18.6a (progress, stop, again with another model, wait for the model), F18.6b, F18.6c (unit), F18.9a (floor view), F18.9c (repair), F18.9d, F18.9e (disk and longest time), F18.10a, F18.10b, F18.10c.
NOT RUN (hardware or real model): F18.1a to F18.1d, F18.2d, F18.2e, F18.3a, F18.3c (window closed on a real window), F18.4a to F18.4f (F18.4f word error rates need the real model and clips), F18.9b (notice is shown by the UI; the engine marks `noticeShown` at the first start), the video branch of `MeetingStart` (starts `VideoRecorder`; compiled, not run), headset unplug.

## Notes for the next temps
- `crates\am-media\examples\live_spike.rs` (M11-B01, not mine) has no `required-features = ["whisper"]`, so `cargo test -p am-media` and `clippy --all-targets` fail without the feature. I ran `--lib --tests`.
- `am-app` does not compile until `engine_backend.rs` handles `EngineEvent::Meeting` and `EngineEvent::Media` (its match on events is exhaustive). A frontend temp wires it (types in the report).
- B08 hook: `Meetings::finish_pass` sets `done`; the notes step goes there (`notes.wanted`, then `writing-notes`). B09 can submit voice jobs with `MediaService::start_pass`-like tickets; tags carry the pass number in the high 32 bits, so voice needs its own number range (use `next_pass` the same way).

---

# M10-B08 notes and M10-B09 voice input (temp worker-m10-backend-4, 2026-11-18)

## Built (am-core, am-engine; nothing in am-app)
- **B08** `am-engine/src/meeting_notes.rs`: `NotesRun` state inside `Meetings` (`meeting.rs` hook at `finish_pass`: transcript written -> `begin_notes`, state `writing-notes`); the brief (`brief()`: folder, `transcript.md` or the parts in order, `suggestions.jsonl` if there, `tasks.json`/`board.md` read only, the six sections, the `proposed-cards` block, the rules, "done to user", 20 minutes); the temp "Meeting notes" through `Floor::start_temp` (parent `user`, so the temps switch and cap do not apply; permission mode of the orchestrator; provider/model from `media.json` `notesProvider/notesModel`, else the orchestrator's); waits with `MeetingWait::Paused` while the orchestrator has a Budget/Limit/BreakerStop/Constrain pause; the end is `Floor::notes_temp_ended`, called from `remove_temp` (`done`, `timeout`, `stopped`); `check_notes` (file + all sections); proposals into `meeting.json`; Chat post "Notes for <title> are ready" (from `app`, to `user`, `work = "meeting:<id>"`); `MeetingNotes` (sets the old `notes.md` aside as `notes-previous.md`); `MeetingCreateCard` (board path: key from settings counter, `todo`, priority high 1 / medium 2 / low 3, `detail`, `meeting`, `meetingAt` in the card's extra fields, key in `meeting.json`, line under `## Cards created`, once per proposal); a floor opened with a meeting still in `writing-notes` marks it failed at the notes step.
- **B09** `am-engine/src/voice.rs` (child module of `media.rs`): `VoiceStart/Stop/Cancel`, microphone to `%TEMP%\AgentMonitor\drafts\voice-<time>.wav`, 4 Hz `Recording`, < 0.3 s -> `Nothing`, `voice_max_seconds` (120) auto-stop, pieces cut by `Chunker`, jobs at priority `Voice` through `start_pass`, `Loading` when the model is not loaded, `Text`/`Nothing`/`Failed`, `voice-input` log line without words, refusal while a meeting records or no model is on disk. `am-core` `kind_of_file`: `voice-*.wav` is kind `audio` (left out of the prompt lines).
- Other: `MediaConfig::notes_limit` (test hook, 20 min), `spawner.rs` (parent `user` takes the orchestrator's permission mode; `remove_temp` calls `notes_temp_ended`), `meeting_off.rs` answers `VoiceStart` with `Failed("built without recording")`.

## Checks
- New tests: `tests/meeting_notes.rs` 4, `tests/voice_flow.rs` 5: all pass (default build, `--test-threads=1`).
- NOT RUN: notes on a paused floor (needs a budget pause; code path only), a real notes temp on a real CLI, voice with the real model/microphone, shortcut and focus rules (UI), voice delay F16.8c with the real model (M10-T02).

## M10-B10 build and docs (same temp)
- `media` feature and the "built without recording" answers: B06 made them; now also `VoiceStart` -> `Voice(Failed("built without recording"))` (tested in `tests/meeting_off.rs`, `--no-default-features`).
- `docs/run.md`: new section "Recording, speech and voice input in the app" (features, off build, first model download, where files go, notes, tests). `docs/architecture.md`: `am-media` crate row, `am-engine` dependency, one row in section 4.
- File headers: `meeting_notes.rs`, `voice.rs`.

## Final checks (default build, `-j 2`, `CARGO_TARGET_DIR=target-m10be`)
- `cargo test -p am-core -p am-media -p am-engine --lib --tests --no-fail-fast -- --test-threads=1`: 738 passed, 1 failed: `queue_flow::agent_messages_in_a_row_become_one_item_and_cancel_files_them` (assert at line 341, `item.source`); it passes alone (8 of 8). Not touched by this work (queue, router unchanged); flaky under the full run, like `guardrails_extra::f8_5` in B06.
- clippy `-D warnings` (`--lib --tests`) clean for am-core, am-engine, am-media and `am-engine --no-default-features`; `cargo fmt` clean.
- Quota: Claude 5-hour window 92% at the end; stopped there (B10 done, nothing in flight).
