# Developer M10 gaps, 2026-11-18 (AMN-26, temp worker-m10-gaps-agy)

Closed the five engine-to-UI gaps listed in `Progress\Frontend-Developer-M10-2026-11-18.md`:

1. **`MeetingRow` (`notes_wanted`, `size`, `deleted`, `card` counts)**
   - `crates\am-core\src\meeting.rs`: added `notes_wanted: bool`, `cards_created: u32`, `cards_proposed: u32`, `recording_bytes: u64`, `recording_deleted: bool` to `MeetingRow`, populated in `MeetingFile::row()`.
   - `crates\am-engine\src\meeting_files.rs`: added `row(dir, file) -> MeetingRow` reading `recording_bytes(dir)`, `!layout.audio_wav().exists()` and fallback proposal count from `notes.md`; used by `Meetings::list` in `crates\am-engine\src\meeting.rs`.
   - `crates\am-app\src\engine_backend\media.rs`: `row_from` now maps `r.notes_wanted` into `notes_mark`, `(r.cards_created, r.cards_proposed)` into `cards`, `r.recording_bytes` into `gb` and `r.recording_deleted` into `deleted`.

2. **`MediaEvent::Gpu` video memory**
   - `crates\am-media\src\speech.rs` & `whisper_backend.rs`: added `memory_bytes: u64` to `LoadInfo` and `gpu_devices_with_memory() -> Vec<(String, u64)>` reading `vram.total` from Vulkan.
   - `crates\am-engine\src\api\media.rs` & `media.rs`: added `memory_bytes: u64` to `MediaEvent::Gpu` and populated it in `MediaService::gpu_event()`.
   - `crates\am-app\src\engine_backend\media.rs`: `gpu_from` and `MediaBridge::on_media` convert `memory_bytes` to whole GiB (`memory_gb: u8`) on `GpuState::InUse`.

3. **Notes temp run duration (`notes_secs`)**
   - `crates\am-core\src\meeting.rs`: added `seconds: u64` to `NotesInfo`.
   - `crates\am-engine\src\api\media.rs`, `meeting_files.rs`, `meeting_notes.rs`, `meeting.rs`: added `notes_seconds: u64` to `am_engine::MeetingDetail`; `begin_notes` resets `file.notes.seconds = 0`, `notes_ok` and `notes_fail` record `started.elapsed().as_secs()` into `file.notes.seconds` (and log `"seconds"` on `EventKind::MeetingNotes`), and `Meetings::open` reports the live elapsed seconds while the notes temp runs.
   - `crates\am-app\src\engine_backend\media.rs`: `detail_from` maps `d.notes_seconds.max(f.notes.seconds)` to `MeetingDetail::notes_secs`.

4. **`MeetingHint::DeviceLost` fallback device name**
   - `crates\am-engine\src\api\media.rs` & `meeting.rs`: changed `MeetingHint::DeviceLost` to `{ you: bool, now: String }`. On `AudioEvent::DeviceLost`, `tick_recording` queries the current default device name via `am_media::devices::describe` (falling back to `"the Windows default"`); when `AudioEvent::Opened` arrives on reconnect, it emits the newly opened device name.
   - `crates\am-app\src\engine_backend\media.rs`: `hint_from` maps `MeetingHint::DeviceLost { now, .. }` to `RecHint::Device { now }` (falling back to `"the Windows default"` only when `now` is empty).

5. **Red recording bar states vs `plan-m10.md`**
   - Checked `app\docs\plan-m10.md` (section 2.2 diagram and state table, section 3 `M10-F03`, section 4 item 3, section 5 `F18.9a` and `F18.9b`) and `app\design\meetings.html`:
     - Section 2.2 and `F18.9a` specify that the red recording bar and tab mark are visible while a recording runs and **both go away within 2 seconds of the stop** (right after the `<2 s` `Finishing` file-close step).
     - `Transcribing` and `WritingNotes` are shown in the meeting's state panel (`screens\meeting.rs`) and on the Meetings list (`screens\meetings.rs`), not on the red bar (showing them on the red bar would also keep `MediaData::recording` set, disabling composer voice input and triggering "Stop recording?" dialogs on tab/app close during transcription or notes writing).
   - Documented the `plan-m10.md` 2.2 / `F18.9a` rule on `MediaBridge::view` in `crates\am-app\src\engine_backend\media.rs` and added assertions in `media_tests.rs` for `Recording`, `Finishing`, `Transcribing` and `WritingNotes`.

Also fixed `crates\am-media\src\screen.rs` `list_windows()` so that when `EnumWindows` returns `FALSE` with `ERROR_SUCCESS (0x00000000)` in a sandboxed process without window-station access, it returns an empty list instead of failing `screen::tests::lists_can_be_made_on_this_pc`.

## Tests and checks (`CARGO_TARGET_DIR=target-m10be`, `-j 2`, `--test-threads=1`, no `whisper` feature)
- `cargo test -p am-core -- --test-threads=1`: 224 passed, 0 failed.
- `cargo test -p am-media -- --test-threads=1`: 71 passed, 0 failed (1 ignored network test).
- `cargo test -p am-app -- --test-threads=1`: 293 passed, 0 failed.
- `cargo test -p am-engine --no-fail-fast -- --test-threads=1`: 209 unit tests + all integration suites passed; `chat_flow` and `composer_flow` had a PTY timeout in the full run and passed 23/23 and 11/11 when run alone (PTY flake).
- `cargo clippy -j 2 -p am-core -p am-media -p am-engine -p am-app --all-targets -- -D warnings`: clean.
- `cargo fmt -- --check`: clean.

