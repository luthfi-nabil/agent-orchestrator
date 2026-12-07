# Spike report M10-B01: media (card AMN-26)

Author: Backend Developer temps `worker-m10-spike` (2026-11-17) and `worker-m10-spike-2` (2026-11-18). Code: `crates/am-media/` (standalone crate with its own `[workspace]`; not in the root `Cargo.toml`). Throw-away programs: `examples/whisper_bench.rs` (c), `audio_spike.rs` (b), `capture_spike.rs` (a). Progress: `Progress/Backend-Developer-M10-spike-2026-11-17.md` and `-11-18.md`.

Test PC: Windows 11, NVIDIA GeForce RTX 4060 (8 GB; 7956 MiB shown by Vulkan) plus an AMD integrated GPU, 32 GB RAM, Rust `stable-x86_64-pc-windows-gnu`. Monitors: 2560x1440, 1920x1080 (rotated) and 1600x900. Everything below was measured on this PC on 2026-11-17/18 unless marked **(unverified)**.

## 1. Verdict

| Item | Result |
|---|---|
| (c) `whisper-rs` + Vulkan on the GNU toolchain | **Builds and runs**, after four build fixes (section 3.2). 29 times faster than real time on the GPU. |
| (c) Model, memory | `large-v3-turbo` uses about 2.0 GiB of video memory. Fits. |
| (b) Microphone + loopback with `cpal` 0.18.2 | Both open, no drift in 25 s, loopback keeps delivering during silence. |
| (a) Screen capture + MP4 with `windows-capture` 2.0.1 | Works, scales down to 720p and 1080p. Each 8 s piece switch loses 0.4 to 0.9 s of picture. Window capture works for a visible window, but delivers nothing for some windows. |
| (d) Iced key release and focus events | Present in Iced 0.14 source; not run in a window. |
| CUDA | Not needed. Not installed. |

## 2. Evidence

### 2.1 Tools installed (2026-11-17, `winget`)
CMake 4.4.4, LLVM 23.1.5 (libclang), Vulkan SDK 1.4.363.0 (`C:\VulkanSDK`, `VULKAN_SDK` set machine wide). No CUDA. MSYS2 (`C:\msys64`, `mingw64` gcc, make) was already there and is the C/C++ compiler for the GNU toolchain.

### 2.2 Model files (`%LOCALAPPDATA%\AgentMonitor\models`)
- `ggml-large-v3-turbo.bin`: 1,624,555,275 bytes, SHA-256 `1fc70f77...bc69`. Both match the Hugging Face header (so the plan's size claim of 1,624,555,275 bytes is **confirmed**).
- `ggml-silero-v5.1.2.bin` (voice detection): 885,098 bytes.
- `ggml-large-v3.bin` (2.9 GiB, header says 3,095,033,483 bytes, sha256 `64d182b4...d1e2`): **not downloaded**; its speed is **(unverified)**.

### 2.3 (c) Speech: `whisper_bench`, large-v3-turbo, English clip of 41.2 s (Windows text to speech, 16 kHz mono)
Command: `whisper_bench <model> <wav> --vad <silero> --lang en|idenauto|auto [--cpu] [--text]`. Greedy sampling, `no_context`, 4 threads.

| Run | Time for 41.2 s of audio | Speed |
|---|---|---|
| Vulkan, first run after a new build (shader compile) | 9.80 s | x4.2 |
| Vulkan, `--lang en`, voice detection first | 1.42 s | x29.0 |
| Vulkan, no voice detection (2 fixed 28 s pieces) | 1.38 s | x29.7 |
| Vulkan, `idenauto` (own piece-by-piece Indonesian/English choice) | 1.95 s | x21.1 |
| Vulkan, `auto` (whisper's own detection) | 1.89 s | x21.8 |
| CPU only (same binary, `--cpu`) | 41.99 s | x1.0 |

- Model load: 0.7 to 1.0 s (file in the Windows cache).
- Voice detection (Silero, runs on the CPU): 0.26 to 0.34 s for 41.2 s; found 14 speech segments, 39.6 s of speech (96 %).
- Video memory (from Vulkan device figures, RTX 4060): 768 MiB before, 2737 MiB after load (+1969 MiB), 2836 MiB after transcription (+2068 MiB). The log lists model 1623.92 MB plus compute buffers (encode 220 MB, decode 100 MB, cross 40 MB, conv 38 MB). Plan claim "about 2 GB": **confirmed**. Other programs used 768 MiB at the start of this run (on 2026-11-17 they used 6.3 GB, so free memory varies a lot).
- Text quality: 106 words; everything correct except the spoken words "Vulkan" written "Fukan" and "CUDA" written "Kuda". No word error rate was computed; no reference text file was made.
- Vulkan picks device 0 (the NVIDIA card) by default; the AMD integrated GPU is listed as device 1 and was not used.
- Not measured: Indonesian or mixed speech (no Indonesian voice on this PC, so there is no test clip; **unverified**), speed with the hardware video encoder running at the same time (plan change C4, **unverified**), `large-v3`, `medium`, `small`, and `GGML_VK_DISABLE_COOPMAT2` effects (set to test the crash in 3.2, no speed comparison made).

### 2.4 (b) Audio: `audio_spike 25 out.wav`, `cpal` 0.18.2, WASAPI
- Host `Wasapi`; 8 output and 7 input devices listed. Both streams: 48000 Hz, 2 channels, F32, buffer 480 frames (10 ms).
- Microphone: 2502 callbacks, 25.02 s of audio in 25.01 s wall clock (ratio 1.0004), longest gap between callbacks 10 ms, no errors.
- Loopback (an input stream opened on the default output device): 2504 callbacks, 25.04 s of audio in 25.03 s (ratio 1.0003), longest gap 11 ms. One message "A buffer underrun or overrun occurred" at 0.0 s (at stream start).
- **Loopback delivers callbacks while the PC plays nothing**: 500 callbacks and peak 0.000 in the first 5 s (silence), then the played clip showed peak 0.68 to 0.96. So no gap fill is needed for silence; the planned silence fill is still the safeguard for a stopped stream.
- The two clocks stay within 1 ms after 25 s. A 60 minute drift test was **not** run (**unverified**; F18.1d measures it).
- Microphone peak was 0.000 all the time: nobody spoke and the default input device may be muted or silent. Microphone level and the "mic = the user" label path are therefore **unverified** on real speech.
- Output file `audio_out.wav` (left mic, right loopback, 16 kHz, naive resample) written; its content was not listened to.
- Device loss and device change while recording: **unverified**.

### 2.5 (a) Screen: `capture_spike <dir> <seconds> <piece_seconds> <w> <h> <fps> [window title]`, `windows-capture` 2.0.1
Source monitor 2560x1440 @ 144 Hz, silence fed as AAC audio from the wall clock, 20 s with 8 s pieces:

| Target | Frames | Frames per second | Longest gap | Piece switch stalls | Files |
|---|---|---|---|---|---|
| 1280x720 @ 30 | 529 | 26.4 | 870 ms | 860 ms, 531 ms | 2.0 MB, 2.4 MB, 0.9 MB |
| 1920x1080 @ 30 | 540 | 26.9 | 589 ms | 581 ms, 435 ms | 2.7 MB, 3.0 MB, 1.3 MB |

- **Scaling down works**: a 2560x1440 source was written as 1280x720 and 1920x1080 (checked with `ffprobe`: H.264, 1280x720, 30 fps, plus an AAC track). Plan claim in section 2.5 ("the encoder pads, scaling a larger one down is checked"): **scaling works; no change to the resolution list**. Scaling a larger source up was not tried.
- **Piece switch loses 0.4 to 0.9 s of picture** at each switch (the encoder is finished and a new one started). The plan said "a few pictures"; the measured loss is up to about 25 frames. Sound is written from the wall clock and is not affected by the stall (the audio of the pieces is **not** checked for gaps, **unverified**). With 10 minute pieces that is about 0.1 % of the picture.
- Frames per second stays about 26.5 to 27 of 30 on a mostly static desktop (Windows only sends a frame when the screen changes unless a minimum interval is set; the example uses `MinimumUpdateIntervalSettings`).
- Size: the test desktop was nearly still, so these sizes are far below the plan's per hour figures (720p 0.8 GB/h, 1080p 1.4 GB/h); the per hour sizes are **unverified**. Extrapolating the 1080p file gives about 0.5 GB/h for a quiet screen only.
- Window capture, desktop app window (1440x998), 6 s: 170 frames, 28.0 fps, longest gap 42 ms, 1.9 MB. Works.
- Window capture of two other windows ("Claude" 1080x801 and "Discord"): the window was found but **no frame arrived** and the program did not end (0 byte file after 40 s). Probable cause: the window was minimized or hidden (**unverified**, not tested after restoring). Needs a watchdog in M10-B04: if no frame arrives within a few seconds show "this window gives no picture" and stop.
- Whether the hardware (graphics card) encoder was used: **unverified** (not measured).
- 10 minute and 60 minute runs, and memory use of a long recording: **unverified**.

### 2.6 (d) Iced 0.14 keyboard and focus (read in the Iced 0.14 source, not run in a window)
`keyboard::Event::KeyReleased`, `ModifiersChanged`, and `window::Event::Focused` / `Unfocused` exist and reach `iced::event::listen_with` (already used in `app/view.rs`). `KeyPressed` has a `repeat` flag. Push to talk can therefore be built; whether focus loss while a key is held always arrives is **unverified**. Keep the 2 minute cap and the click to start/stop way.

## 3. Findings that change the plan and the build notes

### 3.1 The Rust toolchain on this PC is GNU, not MSVC
`rustup` default is `stable-x86_64-pc-windows-gnu`. Visual Studio C++ Build Tools (`VC\Tools`) are **not** installed (only the VS Community shell), so MSVC cannot link. `docs/run.md` said MSVC is required: wrong for this PC. Linking against the Vulkan SDK's `vulkan-1.lib` (an MSVC import library) from the GNU linker works (it linked and ran; the NVIDIA device was found).

### 3.2 Build recipe that works (GNU + Vulkan, `whisper-rs` 0.16.0 / `whisper-rs-sys` 0.15.0)
Each step fixed a failure seen on this PC:

1. **PATH order**: put `C:\msys64\mingw64\bin` first. From bash, MSYS2's `cc1.exe` otherwise dies silently (exit `0xC0000139`, DLL clash).
2. **`/utf-8` flag**: `whisper-rs-sys` 0.15.0 `build.rs` adds the MSVC flag `/utf-8` on every Windows target, which gcc reads as a file name ("linker input file not found"). Patched copy in `crates/am-media/vendor/whisper-rs-sys` (adds it only when `CARGO_CFG_TARGET_ENV == "msvc"`), switched on with `[patch.crates-io] whisper-rs-sys = { path = "vendor/whisper-rs-sys" }` in `crates/am-media/Cargo.toml`.
3. **Short target directory**: CMake's nested Vulkan shader generator project failed with "object file directory has 250 characters" in a deep `target\release\build\...` path. Build with `CARGO_TARGET_DIR=D:\t\am` (short path); the plan's `target` inside `app\crates\...` is too long.
4. **Bindings**: `bindgen` could not find `stdbool.h` and fell back to the bundled Linux bindings, which fail the struct layout checks (`_IO_FILE`). Set `BINDGEN_EXTRA_CLANG_ARGS='--target=x86_64-w64-windows-gnu -isystem C:/PROGRA~1/LLVM/lib/clang/23/include -isystem C:/msys64/mingw64/include'` (the 8.3 name avoids the space in `Program Files`; a path with a space is split).
5. **Library names**: CMake on this setup writes `ggml.a`, `ggml-base.a`, `ggml-cpu.a`, `ggml-vulkan.a` (no `lib` prefix), which `rustc -l static=ggml` does not find. The patched `build.rs` copies them to `OUT_DIR\gnu-libs\lib*.a` and adds that search path.
6. **Crash at the first transcription**: without the next fix the program exited with a segmentation fault at address 0 (`pthread_once` called from `std::_Async_state_commonV2::_M_complete_async` inside `ggml_vk_load_shaders`, found with `gdb`). It happens with the Vulkan backend only (CPU worked). Fix in the patched `build.rs` for the GNU target: link `libstdc++` **statically** (`static=stdc++`, instead of `dylib`) and `libwinpthread` as a whole archive; both copied next to the other libraries. Setting `GGML_VK_DISABLE_COOPMAT` or `COOPMAT2` did not help (tried), so it is not a driver problem. Which of the two link changes alone is enough was not tested (**unverified**).

Full command used (bash):
```
export PATH="/c/msys64/mingw64/bin:/c/Program Files/CMake/bin:$PATH" \
  CARGO_TARGET_DIR='D:\t\am' VULKAN_SDK='C:\VulkanSDK\1.4.363.0' LIBCLANG_PATH='C:\Program Files\LLVM\bin' \
  BINDGEN_EXTRA_CLANG_ARGS='--target=x86_64-w64-windows-gnu -isystem C:/PROGRA~1/LLVM/lib/clang/23/include -isystem C:/msys64/mingw64/include'
cd crates/am-media && cargo build --release -j 1 --features vulkan --example whisper_bench
```
The first build of whisper.cpp with Vulkan takes several minutes; use `-j 1` (the 2026-11-17 build was killed for low memory). A rebuild after the patch took 10 s.

Not tried: the MSVC toolchain (cannot link here), the ready-made `whisper.cpp` program as a helper process (not needed, risk 1 in the plan did not happen), CPU-only build without the Vulkan feature (the runtime `--cpu` switch measured the CPU speed instead: the CPU path of the Vulkan build).

### 3.3 Plan changes (applied in `plan-m10.md` and `run.md`)
- Toolchain: GNU, MSYS2 first in PATH; no Visual Studio C++ Build Tools needed on this PC.
- Build uses a short `CARGO_TARGET_DIR`, the patched `whisper-rs-sys`, and `BINDGEN_EXTRA_CLANG_ARGS`. M10-B03 must move the vendored crate and `[patch]` entry to the root `Cargo.toml` (patches only work in the workspace root) when `am-media` joins the workspace.
- Speed and memory claims confirmed: x29 real time on Vulkan, about 2 GB video memory. The 4060 GPU makes the model the final pass far inside the "after finished" budget; a one hour meeting is about 2 minutes of GPU time **(extrapolated, not measured)**.
- Piece switch: up to about 0.9 s of picture lost per switch (not "a few pictures").
- Window capture needs a "no frames" watchdog.
- `am-media` stays standalone until M10-B03 (nothing in this spike needs it in the workspace).

## 4. Unverified list
Indonesian and mixed language accuracy; word error rates; `large-v3`/`medium`/`small` speed; transcription while the hardware video encoder runs; microphone with real speech; 60 minute drift; device loss; audio continuity across piece switches; hardware encoder use; per hour file sizes on a busy screen; window capture of minimized windows and after restoring; scaling up; Iced push to talk in a real window; which single link change fixes the crash.
