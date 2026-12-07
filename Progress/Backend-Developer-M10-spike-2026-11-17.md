# Backend Developer, M10-B01 spike (card AMN-26), 2026-11-17

Agent: worker-m10-spike (temp). Report target: `app/docs/spike-media.md` (NOT written yet). Plan correction in `plan-m10.md` NOT done yet.

## STOPPED: the system ran low on memory; Claude Code killed my running `cargo build` (whisper.cpp + Vulkan). Not restarted on purpose; restart only when asked / memory is free.

## Done
- Installed with winget: CMake 4.4.4, LLVM 23.1.5 (libclang), Vulkan SDK 1.4.363.0 (C:\VulkanSDK; VULKAN_SDK set machine-wide). No CUDA.
- Scaffolded `crates/am-media` as a STANDALONE crate (own `[workspace]`, not in the root Cargo.toml: no clash with peers). M10-B03 adds it to the workspace members.
- Models in `%LOCALAPPDATA%\AgentMonitor\models`: ggml-large-v3-turbo.bin downloaded, size 1,624,555,275 and SHA-256 1fc70f77...bc69 both match the Hugging Face header (plan size claim: YES). Silero VAD ggml-silero-v5.1.2.bin (885,098 bytes). ggml-large-v3.bin NOT downloaded (partial file deleted; 3,095,033,483 bytes, sha256 64d182b4...d1e2 per header).
- Test speech: `%LOCALAPPDATA%\AgentMonitor\spike\tts_en.wav` (Windows TTS, English, 16 kHz mono, 41 s). No Indonesian voice installed.
- Examples written (compile status unknown): whisper_bench.rs, audio_spike.rs, capture_spike.rs.
- (d) Iced 0.14 by source: `keyboard::Event::KeyReleased`, `ModifiersChanged`, `window::Event::Focused/Unfocused` exist and pass through `iced::event::listen_with` (already used in app/view.rs). KeyPressed has `repeat`. Not run in a window.

## Findings that change the plan
1. Rust toolchain on this PC is `stable-x86_64-pc-windows-gnu` (default). VS Build Tools C++ (`VC\Tools`) is NOT installed (only VS Community shell), so the MSVC toolchain cannot link. `docs/run.md` wrongly says MSVC is required.
2. Under bash, MSYS2 `cc1.exe` fails silently (exit 0xC0000139, DLL clash) unless `C:\msys64\mingw64\bin` is first in PATH.
3. `whisper-rs-sys 0.15.0` build.rs adds the MSVC flag `/utf-8` on every Windows target: breaks the gnu toolchain. Local fix: copy in `crates/am-media/vendor/whisper-rs-sys` (one line) + `[patch.crates-io]`. Whether the gnu + Vulkan (MSVC import lib vulkan-1.lib) link works is UNVERIFIED (build killed).
4. GPU already shows 6.3 GB of 8 GB used by other programs at the time (nvidia-smi): matters for the 2 GB model claim.

## Next
- Restart: bash, `export PATH="/c/msys64/mingw64/bin:/c/Program Files/CMake/bin:$PATH" VULKAN_SDK='C:\VulkanSDK\1.4.363.0' LIBCLANG_PATH='C:\Program Files\LLVM\bin'; cd crates/am-media; cargo build --release -j 2 --features vulkan --example whisper_bench`
- Then run (c), build and run audio_spike (b) and capture_spike (a), write docs/spike-media.md, correct plan-m10.md.
