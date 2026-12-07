# Milestone 10 plan: meeting recorder (Feature 18) and composer voice input (F16.8)

Planner (Fable 5.2), 2026-11-15, card AMN-26. Same shape as `plan-m7.md`. Plan only: no code, no mockups. `plan.md` is not changed by this file; the pointers god should merge are in section 10.

Sources: `CLAUDE.md` (Features 16, 18, 19 with the user decisions of 2026-11-15, priority order), `plan.md` sections 2, 3.10, 4, 5, 6, `plan-m7.md`, `architecture.md`, `review-unfinished-milestones.md` sections 6 and 7 (Q21 to Q24, R18.1 to R18.7, R19.2), the answers on card AMN-26, and a short read of the code (`am-core\spawn.rs`, `am-engine\git.rs`, the key handling in `am-app\src\app.rs`, the `Cargo.toml` files).

**User review gate kept.** No code starts until the user has reviewed this plan and the mockups of M10-D01. Section 8 lists the open questions with a default each; section 9 is the short list the user must decide.

**Checked and not checked.** Library facts were read in the libraries' own documentation on 2026-11-15; nothing was built or run. Every figure about speed, memory use or file size per hour is marked *(unverified)* and is measured in the spike M10-B01 before the rest is built.

A second Planner (worker-m11-plan) plans milestone 11 (meeting assist, Feature 19). The shared parts are in section 2.12 ("Shared parts"). That Planner had not started when this plan was written, so nothing was agreed in conversation: section 2.12 is the contract milestone 11 builds on, and changes to it come back as a message.

## 1. Decisions this plan builds on

| Decision | Source |
|----------|--------|
| Transcription is a local Whisper model, downloaded once, no key; audio never leaves the PC. | User, 2026-11-14 (Q21) |
| PC: NVIDIA RTX 4060 (8 GB video memory), 32 GB RAM. Speech is Indonesian, English and mixed. | User, 2026-11-15 |
| Two recording modes in the first version: video + audio, and audio only. | User, 2026-11-14 (Q22) |
| A temp agent per meeting writes the notes. It proposes cards in the `.md`; the user clicks to create them. It does not change the board. | User, 2026-11-14 (Q23) |
| Voice input in the composer is built here, on the same microphone and Whisper engine. Push-to-talk works only while the app has focus. The transcript text is sent; the audio file is kept. | User, 2026-11-15 (Q11, Q12); `plan.md` 3.10 |
| "After finished" (a summary when the recording stops) belongs to Feature 18. Feature 19 is Realtime only. | Review R19.2; agreed split with milestone 11 |
| Two speaker labels: **You** (microphone) and **Others** (system audio). No per-person split. | Review R18.2 |
| The app is for private use on Windows 11. | User, 2026-11-15 |

Words used below. **Meeting**: one recording with its folder. **Track**: one sound source, `you` or `others`. **Segment**: one piece of transcript with a start time, an end time, a speaker and text. **Final pass**: the transcription made after the recording stops. **Notes temp**: the temp agent that writes `notes.md`. **Speech model**: the Whisper model file. **Voice input**: push-to-talk in the composer.

## 2. Design

### 2.1 What already exists

- Temps: `am-core\spawn.rs` `SpawnRequest { objective, cwd, name, provider, model, isolate, token_cap }`, the spawner in `am-engine\spawner.rs`, teardown when the temp reports `done`.
- Composer (milestone 6): text box, attachment chips, draft files in `%TEMP%\AgentMonitor\drafts\`, the attachment record of `am-core\attachment.rs` (kinds `image`, `file`, `folder`), copy jobs on a helper thread. No microphone button is drawn today.
- Chat (milestone 7): a `done` report of any agent shows in the Done reports box; the app can append a post.
- Board: ticket keys, `tasks.json` under a file lock.
- `am-engine\git.rs` already adds `.agentmonitor/` to `.git\info\exclude`.
- Key events reach the app through `iced::event::listen_with` in `app.rs` (key pressed, window events). Iced is pinned at 0.14.0.
- The engine is one thread with no async runtime. Slow work runs on a helper thread and is polled (`poll_login` is the model).
- No audio, video or network-download code exists anywhere in the workspace.

### 2.2 The flow of one meeting

```
Start dialog  ->  recording  ->  finishing  ->  transcribing  ->  writing notes  ->  done
(title, mode,     (bar with      (files         (final pass,      (notes temp,      (summary shown,
 source, checks)   time, levels)  closed)        progress %)       notes.md)         cards proposed)
                       |              |               |                 |
                       +--------------+---------------+-----------------+-->  failed (reason kept, retry offered)
   app killed while recording  ->  at next start: "interrupted"  ->  repair  ->  transcribing ...
```

| State | What happens | What the user sees |
|-------|--------------|--------------------|
| `recording` | Sound (and video) is captured and written to disk as it comes. | A red recording bar on every screen and every tab: time, the two sound levels, "Mute microphone", "Stop". A red mark on the tab. |
| `finishing` | Files are closed, the last video piece is finished. | "Saving the recording" |
| `transcribing` | The final pass runs on the graphics card. | Progress in percent, with time left *(estimate)*. The app can be used; another meeting cannot start. |
| `writing-notes` | The notes temp reads the transcript and writes `notes.md`. | "Writing notes", with a link to the temp's terminal. |
| `done` | Nothing runs. | The summary (section 2.8), transcript, notes, proposed cards. |
| `failed` | A step failed. Everything written so far is kept. | The reason, and a button for the step that failed: "Transcribe again", "Write notes again". |
| `interrupted` | Found at app start: the state file still says `recording`. | "This recording was cut off at 14:52. Repair and transcribe?" |

Rules:
- One recording at a time for the whole app (there is one microphone and one graphics card). A second start is refused and names the tab that is recording.
- The recording belongs to the floor of the tab it was started in and is saved in that folder. Switching tabs does not stop it.
- Closing that tab, or the app, while recording asks first ("Stop and save the recording?"). A yes stops, saves and goes on with the final pass at the next start.
- Before a start: the microphone and the output device are opened as a test; free disk space is checked (section 2.5); a missing speech model is offered for download but does not block recording (the transcript waits for the model).
- First use: a note says that the other people in the meeting should be told they are recorded (R18.6). It is shown once and can be read again in the settings.
- Not in version 1: pausing a recording. "Mute microphone" writes silence on the `you` track and is marked in the transcript.

### 2.3 On-disk files

In the project folder, visible to the user (not inside `.agentmonitor\`):

```
<project folder>\meetings\<YYYY-MM-DD_HH-mm>_<title slug>\
  meeting.json        state file; written by the app only
  audio.wav           both modes; 16 kHz, 16 bit, 2 channels: left = microphone (You), right = system audio (Others)
  video-001.mp4 ...   video mode only; one piece per 10 minutes; H.264 picture + AAC sound (both tracks mixed, 48 kHz)
  transcript.jsonl    one segment per line; written by the app only
  transcript.md       the readable transcript with times and speakers; written by the app only
  notes.md            written by the notes temp; after it is done only the app adds to it
  suggestions.jsonl   reserved for milestone 11 (Realtime); milestone 10 never writes it
```

- Folder name: local time of the start, then the title in lower case with spaces as `-`, cut at 40 characters; no title gives `meeting`. A name that exists gets `-2`.
- `meetings/**/*.wav`, `meetings/**/*.mp4` and `meetings/**/*.part` are added to `.git\info\exclude` when the project is a git repository (the function of `git.rs`), so recordings are never committed by accident. The `.md` and `.json` files stay visible to git (R18.3).
- Why a 2-channel WAV: it can be played in any player, each speaker is on its own channel for the transcript, and it survives a crash: sound is appended and flushed every 2 seconds, and a cut-off file is repaired by correcting the two length fields in its header. Size: 230 MB per hour.
- Why video in pieces: an MP4 that is not closed properly cannot be played. With 10 minute pieces a crash loses at most the last piece of picture; the sound of the whole meeting is still in `audio.wav`.
- Size per hour *(unverified, measured in M10-B01)*: audio only 0.23 GB; video 720p about 0.8 GB; video 1080p about 1.4 GB.

Machine-wide (the devices and the model belong to the PC, not to a project):

```
%APPDATA%\AgentMonitor\media.json           recording and speech settings (section 2.9)
%LOCALAPPDATA%\AgentMonitor\models\         speech model files: ggml-<name>.bin, <name>.bin.part while downloading
%TEMP%\AgentMonitor\drafts\voice-<time>.wav  voice input drafts (same folder as pasted images)
```

`meeting.json`:

```json
{ "schema": 1, "id": "2026-11-15_14-30_weekly-sync", "title": "Weekly sync",
  "startedAt": "<ISO 8601>", "endedAt": "<ISO 8601 or null>", "seconds": 3611,
  "mode": "video | audio", "assist": "after | realtime",
  "state": "recording | finishing | transcribing | writing-notes | done | failed | interrupted",
  "failedStep": "record | transcribe | notes | null", "error": "<reason or null>",
  "source": { "kind": "screen | window | none", "name": "Display 1 | <window title>", "width": 1920, "height": 1080, "fps": 15 },
  "devices": { "microphone": "<name>", "output": "<name>" },
  "videoPieces": 7, "videoEndedEarly": "<reason or null>",
  "speech": { "model": "large-v3-turbo", "language": "auto-id-en", "gpu": true, "seconds": 212 },
  "notes": { "wanted": true, "temp": "<agent id or null>", "state": "none | running | done | failed", "provider": "claude", "model": "<model id>" },
  "proposals": [ { "index": 0, "title": "...", "card": "AMN-31 or null" } ] }
```

`transcript.jsonl`, one object per line:

```json
{ "seq": 12, "t0": 61.20, "t1": 65.84, "speaker": "you | others", "lang": "id", "text": "...", "pass": "final | live" }
```

- `t0` and `t1` are seconds from the start of the recording.
- In milestone 10 every line has `pass: "final"` and the file is written once, after the recording.
- `transcript.md` is made from it: a header (title, date, length, model, language), then lines `[00:01:01] You: ...`, a new paragraph when the speaker changes or after 30 seconds. A muted stretch reads `[microphone muted 00:12:10 to 00:14:02]`.
- Every type has `serde(default)` on every field; an unknown `schema` larger than 1 is listed as "made by a newer version" and not changed.

### 2.4 Capturing sound

| Topic | Rule |
|-------|------|
| Microphone | The input device chosen in the settings (default: the Windows default). Track `you`. |
| System audio | Everything played on the output device chosen in the settings (default: the Windows default), captured with Windows "loopback" capture. Track `others`. It is the sound of that device, not of one app. |
| Timeline | One clock for both tracks, started with the recording. When the PC plays nothing, Windows delivers no loopback sound, so the gap is filled with silence by the clock. Without this the two tracks drift apart. |
| Format | Each track is turned into one channel at 16 kHz (what Whisper reads) for `audio.wav`. In video mode the two tracks are also mixed at 48 kHz for the sound of the MP4. |
| Levels | The level of each track is sent to the UI four times a second for the two meters. A track silent for 30 seconds while the other is not shows a hint ("no sound from the microphone"). |
| Device lost | A device that goes away (headset unplugged) is retried every 2 seconds on the new Windows default; the gap is silence and is marked in `meeting.json`. The recording does not stop. |
| Echo | Without headphones the microphone also hears the others. Version 1 has no echo cancelling. The final pass drops a `you` segment that overlaps an `others` segment in time and shares 80 % of its words (section 2.6). The start dialog recommends headphones. |
| Tap for milestone 11 | While a recording runs, `AudioTap` hands out both tracks in pieces of about 0.5 seconds (16 kHz, one channel, with the track and the start time). Milestone 10 itself uses it only for the meters. |
| Test input | A WAV file can stand in for a device (`FileSource`), so tests need no microphone and no speakers, and milestone 11 can test with a recorded file (R19.3). |

### 2.5 Capturing video and guarding the disk

| Topic | Rule |
|-------|------|
| Source | Whole screen (one of the displays) or one app window, chosen in the start dialog from a list the app builds (displays by number and size; windows by title and program). The last choice is remembered. |
| How | The Windows Graphics Capture interface. Windows 11 lets the app switch off the yellow capture border; the mouse pointer is recorded. |
| Frame rate | 15 pictures per second by default (enough for slides and shared screens), 30 as an option. |
| Resolution setting | "Same as the source", 1080p or 720p. *(Measured in M10-B01, `spike-media.md` 2.5: the encoder scales a larger source down, 2560x1440 to 1280x720 and 1920x1080 both worked, so the resolution list stands; scaling up was not tried.)* |
| Encoding | H.264 picture and AAC sound in MP4, through the Windows media encoder, which uses the graphics card when it can *(unverified on this PC)*. Bitrate from a quality setting: low, normal (default), high. |
| Window changes | A resized window keeps recording (the picture is padded). A closed window ends the video; the sound keeps recording; `videoEndedEarly` holds the reason and the bar says "video stopped: the window was closed". |
| Pieces | A new `video-NNN.mp4` every 10 minutes. Measured: each switch loses 0.4 to 0.9 s of picture (about 12 to 27 frames at 30 per second; `spike-media.md` 2.5); the sound in `audio.wav` has no gap. |
| Free space before start | The dialog shows the estimate per hour and the free space. Under 2 hours of room: a warning. Under 500 MB: start is refused. |
| Free space while recording | Checked every 30 seconds. Under 300 MB the recording stops cleanly with the reason shown. |
| Longest recording | 4 hours (setting), then it stops by itself and says so. |

### 2.6 Transcription (final pass)

Engine: Whisper through `whisper.cpp`, linked into the app (section 2.11). No key, no account, no network call except the one model download.

| Topic | Rule |
|-------|------|
| Model, default | `large-v3-turbo`, multilingual, 1.5 GiB on disk (1,624,555,275 bytes). About 2.0 GiB of video memory (measured: +1969 MiB after loading, +2068 MiB after a run; `spike-media.md` 2.3). |
| Other models offered | `large-v3-turbo-q5_0` (547 MiB, smaller and a little less exact), `large-v3` (2.9 GiB, the most exact, several times slower *(unverified)*), `medium` (1.5 GiB), `small` (466 MiB, for use without a graphics card). English-only models are not offered. |
| Download | Asked once, with the size, from the public `whisper.cpp` model store on Hugging Face (`https://huggingface.co/ggerganov/whisper.cpp`). Progress and cancel; an interrupted download continues where it stopped; the finished file is checked against a size and SHA-256 kept in the code (values recorded in M10-B05). "Use a file I already have" picks a model from disk, for a PC with no internet. |
| Graphics card | Used through Vulkan by default (works with the installed NVIDIA driver, nothing extra to ship). Measured on the RTX 4060: x29 real time with Vulkan (x1.0 on the processor), so CUDA is not needed and not installed. The Vulkan build on this PC needs the GNU build recipe in `spike-media.md` 3.2. If the graphics card cannot be used the pass runs on the processor, the screen says so, and `small` is suggested. |
| Speed target | 60 minutes of meeting transcribed in 10 minutes or less on this PC *(target; measured in M10-B01 and M10-T02)*. |
| Cutting | Each track is cut at silences into pieces of at most 30 seconds (voice detection). A silent piece is never sent to the model: that is the main guard against Whisper inventing text. |
| Language | Setting: **Auto: Indonesian or English** (default), Indonesian, English, Auto: any language. Whisper picks one language per piece it is given, so the cutting above is what lets a meeting switch language from sentence to sentence. In the default setting the choice is limited to the more likely of Indonesian and English, because Whisper often mistakes Indonesian for Malay. |
| Mixed speech | A sentence that mixes both languages inside itself is written in the language picked for its piece; English words inside Indonesian speech are usually kept, not always. This is a limit of the model and is stated on the settings screen. |
| Hint words | Whisper is given a short list of words to expect: the project folder name, agent names, the titles of open cards, and words the user adds in the settings (names, product terms). Cut at 200 words. |
| Clean-up | Dropped: a piece with no speech found; a segment the model itself marks as "no speech"; the same sentence repeated three or more times in a row; the echo duplicates of section 2.4. Dropped lines are counted in `meeting.json`, not hidden silently. |
| Order | Both tracks are transcribed, then merged by start time into `transcript.jsonl`, then `transcript.md` is written. |
| Progress and stop | Percent of pieces done. "Stop transcribing" leaves the state `failed` (step `transcribe`) with what was done discarded; "Transcribe again" restarts, also with another model. |
| One job at a time | The model is loaded once for the app and serves one job at a time: voice input first, then (milestone 11) live pieces, then the final pass. A voice input waits at most for the piece in work. The model is unloaded 10 minutes after its last use. |

### 2.7 Notes (the temp per meeting)

| Topic | Rule |
|-------|------|
| When | After the final pass, when "Write notes with an agent" was ticked in the start dialog (default: on) or when the user presses "Write notes" later. |
| Who | A temp named "Meeting notes", started by the app on the floor of the meeting through the existing spawner, not isolated in a worktree, working folder = the project folder. Provider and model come from the settings (default: the provider and model of that floor's orchestrator). |
| Temps switch | The notes temp is started by a user action, so the "allow temps" switch (which is about temps the orchestrator asks for) does not block it. Budgets and usage limits apply as to any agent: when the floor is paused the notes wait and the screen says why. |
| What it is told | The path of the meeting folder, `transcript.md` (for a long meeting: the parts, see below), `suggestions.jsonl` when it exists, and that the board is in `tasks.json` and `board.md` (read only). Write `notes.md` with exactly the sections below. Do not change `tasks.json`, do not message other agents, do not write outside the meeting folder. Then report `done` to the user. |
| Long meetings (R18.4) | Above 12,000 words the app also writes `transcript-part-01.md`, `-02`, ... of at most 6,000 words each and tells the temp to read them in order. |
| Sections of `notes.md` (R18.1) | `# <title>` with date, length and people labels; `## Summary` (5 to 10 lines); `## Decisions`; `## Action items` (each with owner and, if said, a date); `## Proposed cards`; `## Links to cards and work` (card keys that were talked about, with one line each); `## Open questions`. A section with nothing to say holds "None". |
| Proposed cards | Inside `## Proposed cards`, one fenced block marked `proposed-cards` holding a JSON list: `[ { "title": "...", "detail": "...", "assignee": "<agent id or empty>", "priority": "low | medium | high", "at": "00:12:40" } ]`. The app reads it and lists each proposal with a "Create card" button. |
| Creating a card | The user's click creates the card through the board's normal path (ticket key from the app, status `todo`). The key is saved in `meeting.json` `proposals[]` and a line is added under `## Cards created` at the end of `notes.md` (`- AMN-31: <title>`). A proposal can be created once. |
| Checks when the temp is done | `notes.md` exists and has every section heading; otherwise the state is `failed` (step `notes`) and "Write notes again" is offered. A missing or unreadable `proposed-cards` block gives notes with no proposals and a hint. |
| Time limit | 20 minutes without `done`: the temp is torn down and the step fails. |
| Where the report shows | The temp's `done` appears in the Done reports box of the Chat (milestone 7). The app also adds one post to the You box: "Notes for <title> are ready", with a link to the meeting. |
| What leaves the PC | The sound and the video never do. The transcript text is read by the notes temp, which is a cloud model. The start dialog says so beside the tick box (as R19.5 asks for milestone 11). Without the tick the meeting ends at `done` with a transcript and no notes. |

### 2.8 "After finished" summary

When the meeting reaches `done`, the meeting's page opens on a summary panel: the `## Summary`, `## Decisions` and `## Action items` of `notes.md`, the proposed cards with their buttons, the length, the model used, and buttons "Open folder", "Open notes", "Open transcript", "Play recording" (hands the file to Windows). With notes switched off the panel shows the first lines of the transcript and "Write notes". This is the "After finished" choice of Feature 19, built here (R19.2). The start dialog already carries the choice **After finished | Realtime**; Realtime is shown as "comes with milestone 11" until that milestone enables it.

### 2.9 Settings ("Recording and speech" screen, app-wide)

`%APPDATA%\AgentMonitor\media.json`, every field with a default:

| Group | Setting | Default |
|-------|---------|---------|
| Speech | Speech model (list with size, "downloaded" mark, download, delete) | `large-v3-turbo` |
| Speech | Language | Auto: Indonesian or English |
| Speech | Extra hint words | empty |
| Speech | Use the graphics card (shows what was found: card name, "in use" or the reason it is not) | on |
| Video | Resolution | Same as the source |
| Video | Pictures per second | 15 |
| Video | Quality | normal |
| Video | Which screen or app | asked at each start; last choice first |
| Sound | Audio output to record (system audio) | Windows default |
| Sound | Microphone | Windows default |
| Sound | Test: both level meters live | |
| Notes | Write notes with an agent after a meeting | on |
| Notes | Provider and model of the notes temp | the floor's orchestrator |
| Voice input | Push-to-talk shortcut | hold Ctrl+Alt+Space |
| Voice input | Longest voice input | 2 minutes |
| Storage | Longest recording | 4 hours |
| Storage | Model folder and its size; "Open folder" | |
| Notice | The first-use recording notice, to read again | |

The five settings Feature 18 names are among these rows: speech model, resolution, which screen or app, audio output, microphone. The mockup marks them.

### 2.10 Voice input in the composer (F16.8)

| Topic | Rule |
|-------|------|
| Where | A microphone button in every composer: under an agent's terminal, the orchestrator's, and the Chat composer (milestone 7). |
| How | Hold the shortcut (default Ctrl+Alt+Space) or hold the button with the mouse; speak; release. A click on the button (no hold) starts, a second click stops. |
| Focus | Only while the Agent Monitor window has focus. If the window loses focus while recording, the recording stops and what was said is transcribed. No system-wide shortcut is registered. |
| While held | The button turns red with a timer and a level meter. Esc cancels and keeps nothing. |
| After release | The sound is transcribed by the same speech model (first in line, section 2.6); the text is put into the text box at the cursor, where the user can correct it. Nothing is sent by itself: the user presses Send or Steer as usual. |
| The audio file | Saved as `voice-<time>.wav` in the drafts folder and shown as a chip "voice 0:07" on the message. On send it is copied into the floor with the other attachments, as the new attachment kind `audio`. An `audio` attachment is kept for the user and is **not** listed among the paths the agent is told to read (no agent can use sound, R6.6). It follows the life of the message's attachments (milestone 6 and 7 rules). Removing the chip before sending deletes the draft file and keeps the text. |
| Limits | Shorter than 0.3 seconds: ignored. Longer than 2 minutes: stops and transcribes. No speech found: "nothing heard", no text. |
| Not available | No model downloaded: the button reads "download the speech model" and opens the settings. While a meeting is recording: the button is off ("recording a meeting"). First use after 10 idle minutes shows "loading the speech model" for a few seconds *(unverified)*. |
| Language | The language setting of section 2.6. |
| Log | One `voice-input` event (seconds, characters, language, milliseconds to transcribe). The text itself is not logged. |

### 2.11 Libraries

All are Rust crates from crates.io, Windows supported, no key. Versions are the newest on 2026-11-15; pin them exactly at scaffolding.

| Crate | Version | Licence | Used for | Windows | Checked |
|-------|---------|---------|----------|---------|---------|
| `windows-capture` | 2.0.1 | MIT | Screen or window capture (Windows Graphics Capture); its `VideoEncoder` writes MP4 with H.264 or HEVC picture and AAC sound (`send_frame`, `send_audio_buffer`, `finish`); lists monitors and windows; border and pointer settings | Windows only (10 and 11) | Docs read. Scaling down, hardware encoding and long runs: unverified |
| `cpal` | 0.18.2 | Apache-2.0 | Microphone capture; system audio by opening an input stream on an output device (WASAPI loopback); device lists | Yes (WASAPI is its default) | Docs read (loopback is documented). Behaviour during silence and device loss: unverified |
| `whisper-rs` | 0.16.0 | Unlicense (wraps `whisper.cpp`, MIT) | Loading the model, transcription with times, language detection, hint prompt, voice detection type (`WhisperVadContext`); features `vulkan` and `cuda` | Builds on this PC only with the GNU toolchain, a short target directory and a patched `whisper-rs-sys` (spike-media.md 3.2) | Built and run 2026-11-18: x29 real time on Vulkan |
| `rubato` | 5.1.0 | MIT or Apache-2.0 | Changing the sample rate (48 kHz to 16 kHz) | Yes (pure Rust) | Version and licence only |
| `hound` | 3.5.1 | Apache-2.0 | Reading and writing WAV | Yes (pure Rust) | Version and licence only |
| `ureq` | 3.5.2 | MIT or Apache-2.0 | The one model download (no async runtime needed) | Yes | Version and licence only |
| `sha2` | 0.11.1 | MIT or Apache-2.0 | Checking the downloaded model | Yes | Version and licence only |

Models: the Whisper model weights are published by OpenAI under MIT; the files are the `ggml` conversions of the `whisper.cpp` project. The small voice-detection model (Silero, about 0.9 MB, from `https://huggingface.co/ggml-org/whisper-vad`) is downloaded with the speech model *(licence to be confirmed in M10-B01; if it does not fit, cutting uses a plain loudness rule written in-house)*.

Not used, and why: `ffmpeg` (a separate program the user would install; licence terms; the Windows encoder is enough), `scap` (cross-platform, less control on Windows), a system-wide hotkey crate (push-to-talk is focus-only by decision), cloud speech services (decision Q21).

Build tools the developer PC needs for the `media` feature (goes into `run.md`): the Rust GNU toolchain `stable-x86_64-pc-windows-gnu` with MSYS2 `mingw64` first in PATH (this PC has no Visual Studio C++ Build Tools, so MSVC cannot link; measured in `spike-media.md` 3.1), CMake, LLVM (for `LIBCLANG_PATH` and `bindgen`), and the Vulkan SDK. Build with a short `CARGO_TARGET_DIR` (for example `D:	m`), `-j 1`, the vendored `whisper-rs-sys` (`/utf-8` fix, library names, static `libstdc++` and `winpthread`) through `[patch.crates-io]` in the workspace root, and `BINDGEN_EXTRA_CLANG_ARGS` (`spike-media.md` 3.2). CUDA is not needed.

### 2.12 Shared parts (the interface with milestone 11)

Milestone 10 builds these; milestone 11 uses them and does not build a second copy. Not yet confirmed by the milestone 11 Planner (it had not started on 2026-11-15); where an earlier message of mine differs from this table (the folder name uses `_` before the title, not a space), this table is right.

| Part | Owner | Contract |
|------|-------|----------|
| Meeting folder and `meeting.json` | M10 | Section 2.3. `assist` is `after` or `realtime`. Milestone 11 adds fields only with `serde(default)`. |
| `transcript.jsonl` | M10 | Section 2.3. In Realtime mode milestone 11's live pass may append `pass: "live"` lines while recording; after the stop the final pass replaces the file in one step with `pass: "final"` lines. Nothing may rely on byte positions across the stop. |
| `suggestions.jsonl` | M11 | Reserved name; format is milestone 11's. The notes temp is told to read it when it exists. |
| Start dialog | M10 | Holds the choice After finished or Realtime; milestone 11 switches Realtime on. `MeetingStart { title, mode, assist, source, notes }`. |
| `am_media::AudioTap` | M10 | Both tracks as pieces of about 0.5 s at 16 kHz while a recording runs. |
| `am_media::speech::Speech` | M10 | One per app; jobs with a priority (voice input, live, final); results through a channel; never blocks the engine thread. |
| `am_media::speech::Chunker` | M10 | Cuts a track at silences, 30 s at most. Used by the final pass; usable for a live pass. |
| `am_media::capture::FileSource` | M10 | A WAV file in place of a device, for tests of both milestones. |
| Engine | M10 | `meeting.rs` (`struct Meetings` owned by `Floor`), `media.rs` (the app-wide service: recorder and speech). Milestone 11 adds its own module with its own state and is given each new segment (`on_segment`); it does not read the sound files. |
| Events | M10 | `EngineEvent::Meeting(MeetingEvent)` with `State`, `Levels`, `Progress`, `Segment(SegmentView)`, `Refused`. `FloorView.meeting: Option<MeetingView>` for the recording bar. |
| Event log | both | Group "meeting": `meeting-start`, `meeting-stop`, `meeting-transcribed`, `meeting-notes`, `meeting-card`, `meeting-failed`, `model-download`, `voice-input`. Milestone 11 adds its own kinds to the same group. |
| Codes | both | Milestone 10: F18.x and F16.8x, tasks `M10-*`. Milestone 11: F19.x, tasks `M11-*`. |

Open with milestone 11: whether its live lines go into `transcript.jsonl` (proposed) or a file of its own. Either works with this plan; the answer changes no milestone 10 task.

### 2.13 Commands, events, views

All in `am-engine\src\api.rs`, used by the UI directly (the single command type of M7-B01).

| Item | Shape |
|------|-------|
| `EngineCommand::MeetingStart` | `{ title, mode: Video or Audio, assist: After or Realtime, source: Option<SourceRef>, notes: bool }` |
| `EngineCommand::MeetingStop`, `MeetingMute { on }` | act on the running recording |
| `EngineCommand::MeetingList`, `MeetingOpen { id }` | ask for the list, or one meeting with its transcript page and notes text |
| `EngineCommand::MeetingTranscribe { id, model }`, `MeetingNotes { id }`, `MeetingStopStep { id }` | run a step again, or stop the running one |
| `EngineCommand::MeetingCreateCard { id, index }` | create the proposed card |
| `EngineCommand::MeetingRepair { id }`, `MeetingDelete { id, what: Recording or All }` | repair an interrupted one; delete the sound and video, or the whole folder (asked twice in the UI) |
| `EngineCommand::MediaSources` | ask for displays, windows, microphones, outputs |
| `EngineCommand::MediaSet(MediaSettings)`, `ModelDownload { name }`, `ModelCancel`, `ModelDelete { name }`, `ModelUseFile { path }`, `MediaTest { on }` | settings, model store, the level test |
| `EngineCommand::VoiceStart { target }`, `VoiceStop`, `VoiceCancel` | voice input; `target` is the composer draft it belongs to |
| `EngineEvent::Meeting(MeetingEvent)` | `State(MeetingView)`, `List(Vec<MeetingRow>)`, `Detail(MeetingDetail)`, `Levels { you, others }`, `Progress { percent, seconds_left }`, `Segment(SegmentView)`, `Refused { reason }` |
| `EngineEvent::Media(MediaEvent)` | `Sources(..)`, `Settings(MediaSettings)`, `Model { name, state, percent }`, `Gpu { name, in_use, reason }` |
| `EngineEvent::Voice(VoiceEvent)` | `Recording { level, seconds }`, `Loading`, `Text { target, text, audio: AttachmentRef, seconds }`, `Nothing`, `Failed { reason }` |
| `FloorView.meeting` | `Option<MeetingView>`: id, title, state, seconds, mode, muted; drives the bar and the tab mark |
| Attachment record | new kind `audio`; `am-core\attachment.rs` leaves it out of the prompt lines |

### 2.14 Where the code goes

`architecture.md` sections 1, 4 and 7. Nothing is added to `floor.rs`, `app.rs`, `engine_backend.rs` or `fake.rs` beyond one call each.

| Crate | New or changed |
|-------|----------------|
| `am-media` (new) | Sound, picture and speech, with no knowledge of floors. Depends on nothing in the workspace. Modules: `devices` (lists), `capture` (microphone, loopback, screen, window, `FileSource`), `mix` (clock, silence fill, sample rate, levels, `AudioTap`), `wav` (append, flush, header repair), `encode` (MP4 pieces), `model` (download, check, list, delete), `speech` (`Speech` worker thread, `Chunker`, language choice, hint prompt, clean-up rules). Windows code is behind `cfg(windows)`; on another system every start returns "not supported on this system". |
| `am-core` | New `meeting.rs`: `meeting.json`, the segment line, folder naming, `transcript.md` text, the split into parts, the `notes.md` section check, the `proposed-cards` reader, size estimates; unit tests beside it. New `media.rs`: `MediaSettings` and defaults. `layout.rs`: `meetings_dir()`, `meeting_dir(id)` and the file names. `attachment.rs`: kind `audio`. `eventlog.rs`: the kinds. |
| `am-engine` | Cargo feature `media` (on by default on Windows) that brings in `am-media`. New `media.rs`: the app-wide service (one recorder, one `Speech`), created by `Engine`, reached from every `Floor` through a handle and polled (`poll_media`). New `meeting.rs`: `struct Meetings` owned by `Floor` (list, state machine, start checks, final pass, repair, delete, git exclude). New `meeting_notes.rs`: the notes temp (brief, start through `spawner`, done and time limit, section check, proposals, `MeetingCreateCard` through `board`). New `voice.rs`: voice input. `protocol.rs`: the notes brief wording. `composer.rs`: the `audio` kind is copied and kept, not announced. `api.rs`: section 2.13. With the feature off, the commands answer `Refused { reason: "built without recording" }`. |
| `am-app` | New `screens\meetings.rs` (list, start dialog), `screens\meeting.rs` (one meeting: states, summary, transcript, notes, proposals), `screens\media.rs` (settings), `screens\recbar.rs` (recording bar), `app\update\meeting.rs`, `app\update\media.rs`, `app\update\voice.rs`, `fake_media.rs` (demo data, no rules). `screens\composer.rs` and `app\update\composer.rs`: the microphone button, the key hold, the `audio` chip. `screens\tabs.rs`: the recording mark. `Screen::Meetings`, `Screen::Meeting(id)`, `Screen::Media`. Key release and window focus events are added to the existing listener in `app.rs` (one arm each). |

Threads in `am-media` (none of them is the engine thread): the sound callbacks of the two devices, one mixer and writer, the capture thread of the screen library, the encoder's own thread, one speech worker, one download. They talk to the engine through channels only.

## 3. Tasks

Owners: DES Designer, BE Backend Developer, FE Frontend Developer, TST Tester. 19 tasks. Criteria codes are in section 5. Nothing starts before the user review gate (plan and mockups).

| ID | Owner | Task | Criteria |
|----|-------|------|----------|
| M10-D01 | DES | Mockups listed in section 4: new `design\meetings.html` (list, start dialog, recording bar, one meeting in every state, summary, transcript, notes, proposed cards), new `design\media-settings.html`, changes to `composer.html` (microphone button, voice chip), `folder-tabs.html` (recording mark), `floor.html` (sidebar entry), `index.html`. Goes to the user for review with this plan. | F18.1-F18.9, F16.8 |
| M10-B01 | BE | Spike, first task after the gate, throw-away programs under `crates\am-media\examples\`, report in `docs\spike-media.md`. (a) Screen and window capture to MP4 with sound: 10 minute pieces, picture lost at a piece switch, scaling to 1080p and 720p, processor and graphics card load, a 60 minute run, size per hour. (b) Microphone and loopback together: silence gaps, drift over 60 minutes, unplugging a headset. (c) `whisper-rs` built with `vulkan` on this PC: time to load, video memory, time for 60 minutes of speech with `large-v3-turbo` and `large-v3`, voice detection, the Indonesian-or-English choice; CUDA is built only if Vulkan misses the speed target. (d) Key release and window focus events in Iced 0.14. Ends with a yes or no per unverified claim of section 2 and the changes to this plan. | F18.4d, risks 1-4 |
| M10-B02 | BE | Formats in `am-core`: `meeting.rs`, `media.rs`, the `layout.rs` paths, attachment kind `audio` (left out of the prompt lines), event kinds, `FloorView.meeting` shape in `api.rs`. Unit tests: every file loads with missing fields; files written before milestone 10 load unchanged; folder names; the transcript text; the split into parts; the section check; the `proposed-cards` reader with broken input. Can run beside M10-B01. | F18.5a, F18.5b, F18.6c, F18.7b, F18.10a |
| M10-B03 | BE | `am-media` sound: device lists, microphone and loopback capture, the common clock with silence fill, 16 kHz conversion, levels, `AudioTap`, the WAV writer with flush every 2 seconds and header repair, device loss and retry, `FileSource`. Tests run on files, with no sound hardware. After M10-B01. | F18.1b, F18.1c, F18.1d, F18.9c |
| M10-B04 | BE | `am-media` picture: display and window lists, capture, MP4 pieces with the mixed sound, frame rate, resolution and quality, window resized and closed, border off, clean stop. After M10-B01; beside M10-B03 (agree on the mixed-sound channel first). | F18.1a, F18.2b, F18.3a |
| M10-B05 | BE | `am-media` speech: model list with sizes and checksums, download with continue and cancel, check, delete, "use a file I have"; the `Speech` worker (load, graphics card or processor, the priority queue, unload after 10 idle minutes); `Chunker`; language choice; hint prompt; clean-up rules. After M10-B01; beside M10-B03 and M10-B04. | F18.4a-F18.4g |
| M10-B06 | BE | Engine recording: `media.rs` (the app-wide service and its handle), `meeting.rs` (`MeetingStart` checks, one recording per app, the state machine and `meeting.json`, stop, mute, free-space guard, longest recording, the 4 Hz levels, list and open, delete, git exclude, the event kinds), `interrupted` found at floor open and `MeetingRepair`, settings and sources commands. Flow test with `FileSource`. After M10-B02, M10-B03; video joins when M10-B04 is done. | F18.1e, F18.3a-F18.3c, F18.5a-F18.5c, F18.9a-F18.9e, F18.10b |
| M10-B07 | BE | Final pass in `meeting.rs`: both tracks through `Chunker` and `Speech`, echo duplicates dropped, merge, `transcript.jsonl` written in one step, `transcript.md` and parts, progress, stop, transcribe again with another model, the pass waits for a model that is still downloading. After M10-B05, M10-B06. | F18.6a-F18.6c, F18.4f |
| M10-B08 | BE | Notes in `meeting_notes.rs`: the brief (`protocol.rs`), the temp through `spawner` outside the temps switch, done and the 20 minute limit, the section check, proposals into `meeting.json`, `MeetingCreateCard` through the board path, the `## Cards created` line, the Chat post, "Write notes again", waiting on a paused floor. After M10-B06; beside M10-B07 (it needs only a `transcript.md` to exist). | F18.6d, F18.7a-F18.7f, F18.8a |
| M10-B09 | BE | Voice input in `voice.rs`: `VoiceStart`, `VoiceStop`, `VoiceCancel`, the draft WAV, limits, the first-in-line speech job, the events, the `audio` attachment through the composer's copy job, refusal while a meeting records or no model is there, the `voice-input` event. After M10-B05; beside M10-B06 to B08. | F16.8a-F16.8h |
| M10-B10 | BE | Build and docs: the `media` cargo feature and the "built without recording" answers, `run.md` (build tools, first model download, where files go), `architecture.md` (crate map row for `am-media`, the table of section 4), file headers. Last backend task. | F18.10c |
| M10-F01 | FE | "Recording and speech" settings screen (`screens\media.rs`): every row of section 2.9, the model list with download progress, the graphics card line, the level test, the notice. Against `fake_media.rs` first. After M10-D01 is approved; needs the M10-B02 shapes. | F18.2a-F18.2e, F18.4a, F18.4b |
| M10-F02 | FE | Meetings screen and start dialog (`screens\meetings.rs`, `Screen::Meetings`, sidebar entry): the list with states, the dialog (title, mode, source list with refresh, After finished or Realtime, notes tick with the "text goes to the agent's provider" line, devices with meters, size estimate and free space, the first-use notice, the refusals). After M10-F01. | F18.1a, F18.1e, F18.3a, F18.9b, F18.9d |
| M10-F03 | FE | Recording bar and marks (`screens\recbar.rs`, `screens\tabs.rs`): the bar on every screen and tab, time, meters, mute, stop, hints ("no sound from the microphone", "video stopped"), the tab mark, the questions on closing a tab or the app while recording. After M10-F02. | F18.9a, F18.3c |
| M10-F04 | FE | One meeting (`screens\meeting.rs`): each state with its progress and buttons, the summary panel, the transcript with times and speaker colours and paging, the notes drawn with `screens\md.rs`, proposed cards with "Create card" and the created key as a link to the board, open folder and files, transcribe again, write notes again, repair, delete with two confirmations. After M10-F02; needs the M10-B07 and M10-B08 shapes. | F18.6a, F18.7c-F18.7e, F18.8a, F18.8b |
| M10-F05 | FE | Voice in the composer (`screens\composer.rs`, `app\update\voice.rs`): the button and its states, key down and key up of the shortcut in the app's key listener, mouse hold and click, stop on focus loss, Esc, text put in at the cursor, the `audio` chip, the three composers (agent, orchestrator, Chat). After M10-F01; beside M10-F02 to F04. | F16.8a-F16.8h |
| M10-T01 | TST | Automatic tests, one or more per lettered criterion that needs no hardware: `am-core\meeting.rs` unit tests, `am-media` tests on files (`FileSource`: clock, silence fill, repair of a cut-off WAV, cutting), `am-engine\tests\meeting_flow.rs` and `voice_flow.rs` with a fake speech worker (start checks, one recording per app, states, interrupted and repair, free-space guard, notes temp on the fake provider, proposals and card creation, old files), UI state tests on `fake_media.rs`. Follows each finished backend task. | F18.1-F18.10, F16.8 |
| M10-T02 | TST | Speech on this PC with the real model and graphics card (a marked test, run by hand: `AM_SPEECH_MODEL`): the download with a break in the middle; speed for 60 minutes of speech; word error rate on three clips (Indonesian, English, a switch between both) for `large-v3-turbo` and `large-v3`; the Malay mistake; a silent 10 minutes gives no text; voice input delay. Report: `docs\test-report-m10.md` with numbers, not only pass or fail. After M10-B07 and M10-B09. | F18.4c-F18.4g, F16.8c |
| M10-T03 | TST | Manual run with real devices and a real CLI from PowerShell (report the quota used): a 10 minute video meeting of one window and a 10 minute audio-only meeting, each to `done` with notes and one card created; a 60 minute video recording for size, drift and piece switches; the app killed while recording, then repair; a headset unplugged; the window closed; disk nearly full (a small test drive); voice input into a Claude Code agent with the shortcut and with focus lost. Last. | F18.1a-F18.1d, F18.3, F18.6d, F18.7, F18.9c, F16.8 |

Order and what runs in parallel:

```
user approves plan + mockups (M10-D01 is drawn before the gate, like every Designer task)
   |
   +-- M10-B01 spike (BE) --------+-- plan corrected from the spike report
   +-- M10-B02 formats (BE) ------+
                                  |
        M10-B03 sound --+         |
        M10-B04 picture +---------+-- M10-B06 recording --+-- M10-B07 final pass --+
        M10-B05 speech --+--------------------------------+-- M10-B08 notes -------+-- M10-B10
                         +-- M10-B09 voice ----------------------------------------+
   M10-F01 settings -- M10-F02 meetings + dialog --+-- M10-F03 bar
        (after B02 shapes)                         +-- M10-F04 one meeting (needs B07, B08 shapes)
        +-- M10-F05 voice (needs B09 shapes)
   M10-T01 behind each backend task -- M10-T02 (after B07, B09) -- M10-T03 last
```

- M10-B03, M10-B04 and M10-B05 are three separate folders of `am-media` and can go to three developers, or one after the other in that order (sound first: audio-only mode and voice input need nothing else).
- A useful first slice, if the work must stop early: M10-B01, B02, B03, B05, B06, B07 with M10-F01, F02, F03 give audio-only meetings with a transcript. Video (B04), notes (B08) and voice (B09, F05) each add to it without changing it. This is the 18a and 18b split of review R18.7, kept as an order of work, not as two releases.
- The Frontend Developer builds every screen against `fake_media.rs` while the backend runs (`architecture.md` section 7).
- Milestone 11 can start its engine work when M10-B06 and M10-B05 are done (it needs `AudioTap`, `Speech`, `Chunker` and the meeting state).
- After the Tester: Reviewer, then Documentation. Quota rule of `CLAUDE.md`: check the usage windows before every dispatch. The long builds (M10-B03 to B06) are better on Claude Sonnet 5.5 than on Antigravity (god's notes of 2026-11-15).

## 4. Mockup work for the Designer (M10-D01)

Own look, the tokens of `styles.css`, the composer block of milestone 6. These mockups go to the user with this plan.

`design\meetings.html` (new; data in `design\mock-meetings.js`)
1. Meetings list for a floor: date, title, length, mode (video or audio), state chip, "notes" and "cards" marks; "Start recording"; empty state with two lines of help.
2. Start dialog: title; mode switch (Video + audio, Audio only); source list (displays, windows with program and title, refresh; hidden in audio mode); the choice After finished or Realtime (Realtime shown as not yet available); "Write notes with an agent" with the line that the transcript text goes to that agent's provider; microphone and output names with two live meters; size estimate per hour and free space; warning and refusal variants (little space, no space, no microphone, another tab is recording, model not downloaded yet); the first-use notice.
3. Recording bar: the red mark, title, time, two meters, "Mute microphone" (and its muted look), "Stop"; hint variants ("no sound from the microphone", "video stopped: the window was closed", "disk almost full"); how it sits above every screen.
4. One meeting, one panel per state: saving; transcribing with percent and time left and "Stop"; writing notes with the link to the temp; done; failed for each step with its button; interrupted with "Repair and transcribe".
5. Summary panel (After finished): summary, decisions, action items, proposed cards, the buttons of section 2.8; the variant with notes switched off.
6. Transcript view: times, **You** and **Others** in two colours, language mark when it changes, the muted stretch, "load more", search within the transcript is not drawn (not in version 1).
7. Notes view: the fixed sections; a proposed card row (title, detail, assignee, priority, time in the meeting, "Create card"), the created look (card key as a link), "Cards created".
8. Delete: the two confirmations ("Delete the recording, keep the notes" and "Delete everything").
9. Closing a tab or the app while recording: the question.

`design\media-settings.html` (new)
1. Every row of section 2.9 in its groups, the five settings of Feature 18 marked.
2. Model list: name, size, what it is good for in one line, downloaded mark, download with progress and cancel, "continue download", check failed, delete, "use a file I already have".
3. Graphics card line: found and in use; found but not usable (reason); none (runs on the processor, suggests the small model).
4. Sound test with both meters; the shortcut field for push-to-talk (press the keys to set it).
5. The note on mixed Indonesian and English speech, and the first-use notice.

`design\composer.html`
1. Microphone button: idle, held (red, timer, meter), "loading the speech model", transcribing, "nothing heard", failed, not available (no model; recording a meeting).
2. The voice chip "voice 0:07" among the other chips; the text arriving in the box.

`design\folder-tabs.html`
1. A tab that is recording (red mark with the time); with the other badges.

`design\floor.html`
1. Sidebar entries "Meetings" and, under the settings group, "Recording and speech".

`design\index.html`
1. Links to the two new files and the list of defaults chosen.

## 5. Acceptance criteria

F18.1 to F18.6 map one to one to the bullets of Feature 18 in `CLAUDE.md`. F18.7 is the user's answer Q23, F18.8 the "After finished" choice moved here from Feature 19, F18.9 safety (R18.4, R18.6), F18.10 formats and build. F16.8 is the voice bullet of Feature 16. The Tester reports pass or fail per letter, with the measured number where one is asked. Numbers are defaults; each is a setting.

| Code | Criterion | Milestone |
|------|-----------|-----------|
| F18.1 | A meeting is recorded: the screen (whole screen or one app window), system audio, and the microphone, labelled as the user (detail: F18.1a-F18.1e) | 10 |
| F18.2 | Settings: transcription model, video resolution, which screen or app, which audio output, which microphone (detail: F18.2a-F18.2e) | 10 |
| F18.3 | Two recording modes: video + audio, and audio only (detail: F18.3a-F18.3c) | 10 |
| F18.4 | Transcription by a local Whisper model, downloaded once, no key, nothing leaves the PC, on the graphics card, for Indonesian, English and mixed speech (detail: F18.4a-F18.4g) | 10 |
| F18.5 | The recording is saved in the folder of the current tab, under a dated meeting folder (detail: F18.5a-F18.5c) | 10 |
| F18.6 | After recording it is transcribed; the transcript and the notes (decisions, action items, links to cards and work) are `.md` files next to the recording (detail: F18.6a-F18.6d) | 10 |
| F18.7 | A temp per meeting writes the notes and proposes cards; a card exists only after the user's click (detail: F18.7a-F18.7f) | 10 |
| F18.8 | "After finished": when the meeting is done its summary is shown (detail: F18.8a, F18.8b) | 10 |
| F18.9 | Recording is always visible, announced once, and safe against a crash and a full disk (detail: F18.9a-F18.9e) | 10 |
| F18.10 | Old files load unchanged, the events are logged, and the app builds and runs without the recording feature (detail: F18.10a-F18.10c) | 10 |
| F16.8 | Voice: push-to-talk while the app has focus, transcribed to text by the local Whisper engine; the text is sent and the audio file is kept on the PC (detail: F16.8a-F16.8h) | 10 |

| Code | Check |
|------|-------|
| F18.1a | The start dialog lists every display and every open app window; a recording of the chosen one plays back showing that display or that window only |
| F18.1b | Sound played by the PC during the recording is on the right channel of `audio.wav`; with nothing playing the channel is silent and the file has the full length |
| F18.1c | Speech into the microphone is on the left channel and every segment from it has speaker `you`, shown as "You"; system audio segments are "Others" |
| F18.1d | After 60 minutes the two channels and the video are less than 0.5 seconds apart (measured with a clap played and heard at the start and the end) |
| F18.1e | A second start while one recording runs is refused and names the tab that is recording; a recording keeps running when the user switches tabs |
| F18.2a | The speech model can be chosen, downloaded and deleted in the settings; the next transcription uses the chosen one and `meeting.json` names it |
| F18.2b | Video resolution ("same as the source", 1080p, 720p), pictures per second and quality are settings and the recorded file has them (the list of resolutions follows the spike result, section 2.5) |
| F18.2c | The screen or app is chosen at each start, with the last choice first |
| F18.2d | The audio output to record can be chosen from the list of output devices; sound played on another device is not recorded |
| F18.2e | The microphone can be chosen from the list of input devices; both meters move in the settings test |
| F18.3a | Video + audio mode writes `video-NNN.mp4` pieces with picture and sound, and `audio.wav` |
| F18.3b | Audio only mode writes `audio.wav` and no video file, and never opens the screen capture |
| F18.3c | In video mode, closing the recorded window ends the video and keeps the sound recording; the bar and `meeting.json` say why |
| F18.4a | The model is downloaded once, after a question that shows its size; a second meeting downloads nothing |
| F18.4b | A download broken off continues from where it stopped; a file with a wrong checksum is refused and not used |
| F18.4c | During recording and transcription the app opens no network connection (checked with the network unplugged: a meeting is recorded and transcribed to the end); no key or account is asked for anywhere |
| F18.4d | The graphics card is used: the settings name it "in use", and 60 minutes of speech are transcribed in 10 minutes or less on this PC with the default model (the measured time is reported) |
| F18.4e | With the graphics card switched off in the settings the same meeting is transcribed on the processor and the screen says so |
| F18.4f | Word error rate on the test clips with the default model and language setting: English at most 10 %, Indonesian at most 15 %; on the clip that switches language each piece is written in its own language; no Indonesian piece is written as Malay (the measured rates are reported; targets are confirmed or changed after the spike) |
| F18.4g | Ten minutes of silence on both tracks give no segment |
| F18.5a | The files are in `<folder of the tab>\meetings\<date_time>_<title>\`; a meeting started in tab A is never written into tab B's folder |
| F18.5b | `meeting.json` holds the title, times, mode, source, devices, model and state, and the Meetings list shows it after an app restart |
| F18.5c | In a git project the `.wav` and `.mp4` files do not show in `git status`; the `.md` files do |
| F18.6a | When the recording stops, transcription starts by itself and shows progress; it can be stopped and run again, also with another model |
| F18.6b | `transcript.md` lists every segment with its time and "You" or "Others", in time order across both speakers |
| F18.6c | A transcript above 12,000 words is also written as parts of at most 6,000 words |
| F18.6d | `notes.md` is in the meeting folder and has the sections Summary, Decisions, Action items, Proposed cards, Links to cards and work, Open questions, each filled or "None" |
| F18.7a | After the transcript, one temp is started for that meeting on that floor; it is torn down when it reports done; it runs even when the temps switch is off; on a floor paused by a budget it waits and the screen says why |
| F18.7b | The notes temp changes neither `tasks.json` nor `board.md` (the files are the same before and after) |
| F18.7c | Each proposed card shows with a "Create card" button; a click creates one `todo` card with a ticket key, the title and the detail; the key is shown on the proposal and under "Cards created" in `notes.md`; a second click is not possible |
| F18.7d | Notes with a missing section, or no `done` within 20 minutes, put the meeting in `failed` at the notes step with the transcript kept; "Write notes again" starts a new temp |
| F18.7e | With "Write notes with an agent" unticked no temp is started and the meeting ends at done with a transcript; "Write notes" starts it later |
| F18.7f | The notes temp's `done` shows in the Chat's Done reports box and one post "Notes for <title> are ready" shows in the You box |
| F18.8a | When a meeting reaches done its page shows the summary, decisions, action items and proposed cards without the user opening a file |
| F18.8b | The start dialog offers After finished and Realtime; milestone 10 records with After finished and shows Realtime as not yet available |
| F18.9a | While a recording runs, a red bar with the running time is visible on every screen and every tab, and the recording tab carries a mark; both go away within 2 seconds of the stop |
| F18.9b | The first recording shows the notice about telling the other people; it is not shown again, and can be read in the settings |
| F18.9c | The app is killed 5 minutes into a recording: at the next start the meeting is listed as interrupted; after "Repair" `audio.wav` plays for about 5 minutes (at most 2 seconds missing), the finished video pieces play, and the transcript is made |
| F18.9d | With less than 500 MB free the start is refused with the reason; with less than 2 hours of room a warning shows and the start is allowed |
| F18.9e | When free space falls under 300 MB during a recording, it stops by itself, the files are closed and playable, and the reason is shown; the same at the longest recording time |
| F18.10a | `settings.json`, `queue.json`, inbox and outbox files, `tasks.json` and `app.json` written before milestone 10 load unchanged; a floor with no `meetings\` folder shows an empty list |
| F18.10b | The log holds `meeting-start`, `meeting-stop`, `meeting-transcribed`, `meeting-notes`, `meeting-card`, `meeting-failed`, `model-download` with the fields of section 2.12; no transcript text is in the log |
| F18.10c | Built with the `media` feature off, the app starts, every other screen works, and the Meetings screen says recording is not part of this build |
| F16.8a | Holding the shortcut (default Ctrl+Alt+Space) in the app records the microphone; releasing it puts the spoken text into the composer's text box at the cursor; nothing is sent until the user sends |
| F16.8b | The same works by holding the microphone button with the mouse, and by one click to start and one to stop, in the composer of an agent, of the orchestrator and of the Chat |
| F16.8c | For 10 seconds of speech the text appears within 3 seconds of the release when the model is loaded (the measured time is reported) |
| F16.8d | With another window in front the shortcut does nothing; when the app loses focus during a hold, the recording stops and what was said is transcribed |
| F16.8e | The message carries a chip "voice" with its length; after sending, the WAV file is in the floor's attachment folder for that message, and the text typed to the agent does not list it |
| F16.8f | Esc during a hold keeps no text and no file; removing the chip before sending deletes the draft file and keeps the text |
| F16.8g | With no speech model the button says so and opens the settings; while a meeting is recording the button is off with the reason |
| F16.8h | A hold shorter than 0.3 seconds does nothing; at 2 minutes the recording stops and is transcribed; silence gives "nothing heard" and no text |

## 6. Risks

| # | Risk | Effect | Handling |
|---|------|--------|----------|
| 1 | The speech library does not build on this PC, or Vulkan is too slow | No transcription, or long waits | Spike M10-B01 (c) done 2026-11-18: it builds (GNU recipe) and runs x29 real time, so this risk did not happen; if a later machine fails, the fallback is the ready-made `whisper.cpp` program run as a helper process (same model files, slower to start), decided in the spike report |
| 2 | The video encoder cannot scale, or a piece switch loses seconds of picture | Resolution setting or 10 minute pieces do not work as drawn | Spike (a); fallbacks named in section 2.5 (source size only; longer pieces); the sound is never affected |
| 3 | System audio and microphone drift apart, or loopback stops during silence | Transcript times and speakers go wrong | One clock with silence fill (section 2.4); spike (b); criterion F18.1d measures it over 60 minutes |
| 4 | Iced 0.14 does not report key release or focus loss reliably | Push-to-talk sticks | Spike (d); the click-to-start and click-to-stop way works without it; a recording also ends at 2 minutes |
| 5 | Whisper invents text in silence or repeats a line | Wrong notes | Silent pieces are never sent; the clean-up rules; counts of dropped lines are kept; F18.4g |
| 6 | Mixed Indonesian and English inside one sentence, or Indonesian read as Malay | Lower accuracy than the user expects | Per-piece language limited to the two; hint words; `large-v3` offered for hard recordings; the limit is stated on the settings screen; rates are measured, not promised |
| 7 | No headphones: the others are heard twice | Double lines under "You" | Duplicate removal in the final pass; headphones recommended in the dialog; true echo cancelling is a later item |
| 8 | Video memory: recording with the hardware encoder while the model is loaded (voice input, or milestone 11's live pass) | Slow or failed transcription | Model memory measured in the spike; 8 GB is expected to be enough for `large-v3-turbo` *(unverified)*; the final pass runs after the recording, not during |
| 9 | A crash while recording | Lost meeting | WAV flushed every 2 seconds and repairable; video in pieces; `interrupted` state and repair (F18.9c) |
| 10 | Disk fills up | Broken files | Estimate and checks before and during (F18.9d, F18.9e); 4 hour limit |
| 11 | The transcript text goes to a cloud model through the notes temp | The user did not expect it after "nothing leaves the PC" | Said in the start dialog; the tick box; without it everything stays local |
| 12 | The notes temp edits the board or wanders | Unwanted changes | The brief forbids it; the check F18.7b; proposals are data the app reads, cards are made only by the click; 20 minute limit |
| 13 | Recording other people | Legal and trust | Visible bar, first-use notice (R18.6); the app records only when the user starts it, never by a schedule or an agent (no file-protocol command starts a recording) |
| 14 | The model download site changes or is unreachable | No first transcription | "Use a file I already have"; the address is one constant; the recording itself never needs the model |
| 15 | New build tools (CMake, LLVM, Vulkan SDK) and a 1.5 GB model make the build and tests heavier | Slower work for every developer | The `media` feature can be switched off; speech tests are marked and run by hand; `run.md` lists the tools |
| 16 | `am-media` code is Windows only | Against the first assumption of a portable core | Its own crate behind a feature with a "not supported" answer elsewhere (R18.5) |
| 17 | Milestone 11 plans a different interface | Rework | Section 2.12 is the contract its Planner is told to build on; god merges both plans and checks the table |
| 18 | The Claude usage windows fill during the build or the manual test | Work stops half way | Quota check before each dispatch; progress files; M10-T03 notes the quota used; the notes temp costs one short agent session per meeting |

## 7. What is not in milestone 10

- Realtime transcription, live suggestions and the always-on-top window (milestone 11).
- Telling apart more than two speakers; names of the other people.
- Echo cancelling and noise removal.
- Pausing and continuing a recording; cutting or joining video; one MP4 for the whole meeting.
- Recording the sound of one app only; recording a region of the screen; the webcam.
- A system-wide push-to-talk shortcut; dictation into the terminal pane itself.
- Search across transcripts; export to other formats (subtitles, Word).
- Starting a recording from an agent, a mission or a webhook.
- Automatic deletion of old recordings.
- Windows 10 testing, macOS and Linux.

## 8. Open questions for the user

Written for a reader who does not program. Each has a recommended default; the default is what gets built unless the user says otherwise at the review.

| # | Question | Why it matters | Recommended default |
|---|----------|----------------|---------------------|
| U1 | The notes are written by an AI agent, so the **text** of the meeting (not the sound) is sent to that agent's provider, for example Anthropic. Is that all right? | You chose "nothing leaves the PC" for transcription. Notes by an agent cannot stay fully local. | Yes, with a tick box on every start ("Write notes with an agent", on by default) and the fact stated beside it |
| U2 | Which agent writes the notes? | It uses your subscription quota: about one short session per meeting. | The same provider and model as the orchestrator of that folder; changeable in the settings |
| U3 | Which speech model first: the fast one (`large-v3-turbo`, 1.5 GB download) or the most exact one (`large-v3`, 2.9 GB, several times slower)? | Speed against accuracy on mixed Indonesian and English. | The fast one by default; the exact one stays one click away, and a meeting can be transcribed again with it |
| U4 | Video quality: same size as your screen, at 15 pictures per second? About 1 to 1.5 GB per hour (to be measured). | Disk space. | Yes; 720p and 30 pictures per second as options |
| U5 | Should old recordings be deleted by themselves after some time? | Disk space against losing something you wanted. | No. Nothing is deleted unless you press Delete |
| U6 | Do you use headphones in meetings? Without them your microphone also hears the others, and their words can show up twice. | How good the "You" and "Others" labels are. | The app removes the doubles as well as it can and recommends headphones; real echo removal is left for later |
| U7 | Is "Indonesian or English" the right language choice, or do meetings use other languages too? | A narrower choice makes fewer mistakes (Indonesian is often mistaken for Malay). | Indonesian or English; "any language" is one setting away |
| U8 | Voice input keeps the sound file with the message, for you only; the agent gets the text. Keep it, or throw the sound away after the text is made? | Privacy and disk space. | Keep it with the message (it is removed when the message's attachments are removed) |
| U9 | Push-to-talk shortcut: hold Ctrl+Alt+Space? | Habit; it must not clash with keys you use. | Ctrl+Alt+Space, changeable in the settings |
| U10 | Do you need a Pause button during a recording? | It makes video and timing more complex. | No in the first version; "Mute microphone" is there |
| U11 | To build this, three free developer tools are installed on your PC (CMake, LLVM, the Vulkan SDK; about 1 GB), and maybe NVIDIA's CUDA toolkit (about 3 GB) if the first way is too slow. All right? | Without them the speech part cannot be built. | Yes; CUDA only if the test shows it is needed |
| U12 | To measure accuracy the Tester needs speech samples. Will you give three short recordings of your own (Indonesian, English, mixed, 2 minutes each)? | Public samples do not sound like your meetings. | Public free samples for Indonesian and English; the mixed case is judged by you in your own test |
| U13 | The recordings go into a visible folder `meetings` inside your project, and sound and video are kept out of git. All right? | Where you find them, and that they are not committed by accident. | Yes |
| U14 | May the first technical test (small throw-away test programs, no product code) run while you are still reviewing the mockups? | It would confirm the speed and size figures before you decide. | No, it waits for your approval like all other work, unless you say otherwise |
| U15 | A recording stops by itself after 4 hours. Is that long enough? | A forgotten recording fills the disk. | 4 hours, changeable in the settings |

## 9. What the user must decide

Before any work starts:

1. **Approve this plan and the mockups** (M10-D01), or say what to change.
2. **U1: may the meeting's text go to an AI agent for the notes?** Recommended: yes, with a tick box per meeting.
3. **U3: fast model or most exact model as the default?** Recommended: the fast one.
4. **U11: may the developer tools be installed on the PC?** Recommended: yes.
5. **U14: may the technical test run before your review is finished?** Recommended: no.

Everything else in section 8 can be left to its default and changed later in the settings.

## 10. Pointers for `plan.md` and `CLAUDE.md` (for god to merge)

- `plan.md` 2.1: add crate `am-media` (library; sound and screen capture, MP4 pieces, model download, Whisper; Windows only, behind the `media` feature of `am-engine`; must not hold floor logic or UI). Key dependencies: `windows-capture`, `cpal`, `whisper-rs` (feature `vulkan`), `rubato`, `hound`, `ureq`, `sha2`.
- `plan.md` 2.2: module rows `media` (app-wide recorder and speech service), `meeting` (`struct Meetings` owned by `Floor`), `meeting_notes`, `voice`; milestone 10; `plan-m10.md`.
- `plan.md` 2.3: screens "Meetings: list, start dialog, recording bar, one meeting" (`meetings.html`) and "Recording and speech settings" (`media-settings.html`), milestone 10.
- `plan.md` 2.4: `<project folder>\meetings\<date_time>_<title>\` with its files (outside `.agentmonitor\`); machine-wide `media.json`, `%LOCALAPPDATA%\AgentMonitor\models\`.
- `plan.md` 2.5: attachment kind `audio` (kept for the user, not announced to the agent); `meeting.json`; the segment line.
- `plan.md` 3.9 event log: group "meeting" with the eight kinds of section 2.12.
- `plan.md` 3.10, row Voice: "built in milestone 10, `plan-m10.md` section 2.10".
- `plan.md` section 4, row 10: "planned in `plan-m10.md`"; section 5 "Milestones 10 and 11": pointer to sections 3 and 4 of this file; section 6: F18.1 to F18.10 and F16.8a to F16.8h from section 5; section 7: the rows of section 6 here; section 8: the hand-off below.
- `CLAUDE.md` Specs: "Milestone 10 plan: `app\docs\plan-m10.md` (user review gate)"; Feature 18's open question for the Planner is answered (local Whisper through `whisper.cpp`); "After finished" is built in milestone 10.
- `run.md`: updated by M10-B10, not now.

Hand-off (user review gate first):
- Designer: M10-D01 (section 4), then the user reviews the plan and the mockups.
- Backend Developer: M10-B01 (spike) and M10-B02; then M10-B03, B04, B05; then B06; then B07, B08, B09; B10 last.
- Frontend Developer: M10-F01 after the gate and the M10-B02 shapes; then F02; then F03, F04, F05.
- Tester: M10-T01 behind each backend task; M10-T02 after B07 and B09; M10-T03 last.
- Milestone 11: may start its engine work after M10-B05 and M10-B06.


## 11. Changes accepted from milestone 11 (god, 2026-11-16)

plan-m11.md section 2.13 changes C1-C4 are accepted for the milestone 10 tasks: C1 streaming Chunker (M10-B05); C2 Speech can cancel waiting jobs of a priority and report seconds waiting (M10-B05); C3 clean-up rules as functions on segments (M10-B05/B07); C4 spike M10-B01 (c) also measures live pieces during a video recording. Open point 2.12 answered: live transcript lines go into transcript.jsonl (pass=live).


## 12. User decisions (2026-11-16)

- U1: yes, the meeting text may go to an AI agent for the notes, with a tick box per meeting.
- U3: default speech model large-v3-turbo (fast).
- U11: CMake, LLVM and the Vulkan SDK may be installed; CUDA only if speech is too slow.
- U14: spikes wait until the user has reviewed the plan and mockups.
- Other questions: planner defaults.
