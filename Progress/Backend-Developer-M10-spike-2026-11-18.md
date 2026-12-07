# Backend Developer, M10-B01 spike resume (card AMN-26), 2026-11-18

Agent: worker-m10-spike-2 (temp). Continues `Backend-Developer-M10-spike-2026-11-17.md`.

## Done so far
- Free RAM before build: ~3.4-3.5 GB (limit 3 GB). Builds run with `-j 1`, one at a time.
- Found: `crates/am-media/Cargo.toml` had NO `[patch.crates-io]` (the 11-17 note said it did). First build failed: `c++.exe: error: /utf-8: linker input file not found` in the CMake compiler check.
- Fix applied: `vendor/whisper-rs-sys/build.rs` adds `/utf-8` only when `CARGO_CFG_TARGET_ENV == "msvc"`; `[patch.crates-io] whisper-rs-sys = { path = "vendor/whisper-rs-sys" }` added to Cargo.toml.

## In flight
- Build 2: whisper_bench with `--features vulkan` (GNU toolchain).

## Next
- Run whisper_bench; then audio_spike and capture_spike; write `app/docs/spike-media.md`; correct `plan-m10.md` and `run.md`.

## Part (c) whisper_bench: DONE (GNU + Vulkan works after 4 fixes in vendor/whisper-rs-sys/build.rs + env)
1. `/utf-8` only for msvc target. 2. Short target dir (`CARGO_TARGET_DIR=D:\t\am`): CMake 250-char object path limit broke the nested vulkan-shaders-gen project. 3. bindgen needs `BINDGEN_EXTRA_CLANG_ARGS` with clang + mingw include dirs (else the bundled Linux bindings are used and fail layout asserts). 4. CMake names libs `ggml.a`; copied as `libggml.a`; libstdc++ linked statically + winpthread whole-archive (else SIGSEGV at address 0 in std::async/pthread_once inside ggml_vk_load_shaders).
- Result, large-v3-turbo, RTX 4060, 41.2 s English clip: first run 9.8 s (shader compile), warm 1.4 s (x29 real time) with VAD or without; idenauto 1.95 s; CPU only (4 threads, same binary, `--cpu`) 41.99 s (x1.0). Model load 0.9 s. VRAM +1969 MiB after load, +2068 MiB after run (nvidia-smi/ggml). Text: 106 words correct except "Vulkan"->"Fukan", "CUDA"->"Kuda".
## Next: audio_spike (b), capture_spike (a), spike-media.md, plan-m10.md + run.md corrections.

## DONE (2026-11-18)
(b) audio: mic+loopback ok, no drift in 25 s, loopback delivers during silence. (a) capture: scaling to 720p/1080p ok, 0.4-0.9 s picture lost per piece switch, visible-window capture ok, minimized windows give no frames (watchdog needed). Report `app/docs/spike-media.md`; plan-m10.md and run.md corrected. Nothing committed. Build output in D:\t\am (outside the repo).
