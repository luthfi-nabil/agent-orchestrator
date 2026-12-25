# Agent Monitor: build and run

Written by Planner on 2026-11-12. No code exists yet: these steps apply once task M1-B01 (workspace scaffold) in `plan.md` is done. Crate and binary names come from `plan.md` section 2.1. Update this file if they change.

## 1. What you need

| Tool | Why | Check |
|------|-----|-------|
| Rust stable, via rustup | Build | `rustc --version` |
| Rust linker for Windows: Visual Studio Build Tools "Desktop development with C++" (MSVC toolchain), or on a PC without them the GNU toolchain (`rustup default stable-x86_64-pc-windows-gnu`) with MSYS2 `mingw64` | Rust's linker on Windows | `cl` in a Developer prompt, or `rustc -vV` shows `host: x86_64-pc-windows-gnu` and `gcc --version` works with `C:\msys64\mingw64\bin` first in PATH |
| Git | Temp worktrees; the repo itself | `git --version` |
| Claude Code CLI, logged in with your subscription | Runs Claude agents | `claude --version`, then start `claude` once and confirm you are signed in |
| Antigravity CLI, logged in (optional) | Runs Antigravity agents | Command name not yet confirmed (plan.md, assumption A2). Set it in the app's settings. |

No API key is needed or used. The app starts the CLIs you are already logged into.

## 2. Build

Run from `D:\Koding\AgentMonitor\app\` (PowerShell). The folder is already a git repository.

```powershell
cargo build --workspace            # debug build
cargo build --workspace --release  # release build
```

Output: `target\debug\agent-monitor.exe` or `target\release\agent-monitor.exe`.

**Release build on this PC.** Put MSYS2's MinGW bin folder first in `PATH` before a release build. Without it, `ring` fails because `gcc` is not found by cc-rs:

```powershell
$env:PATH = "C:\msys64\mingw64\bin;$env:PATH"
cargo build --workspace --release
```

## 3. Run

```powershell
cargo run -p am-app                # debug
.\target\release\agent-monitor.exe # release
```

First run:
1. Choose "Open folder" and pick a project folder.
2. The app creates `<folder>\.agentmonitor\` (the floor) and one orchestrator agent, `lead`.
3. Use "New agent" to add agents: name, working folder, provider, model, role, goal.
4. Select an agent to watch its terminal and type into it.

## 4. Test and check

```powershell
cargo test --workspace                       # unit and integration tests (use a fake provider, no CLI login needed)
cargo fmt --all -- --check                   # formatting
cargo clippy --workspace --all-targets -- -D warnings
```

Manual acceptance runs with the real Claude Code CLI are listed per milestone in `plan.md` (for example M1-T03). Results go in `D:\Koding\AgentMonitor\Progress\`.

## 5. Where data lives

| What | Where |
|------|-------|
| Floor files (agents, messages, tasks, log) | `<project folder>\.agentmonitor\` |
| Open folders, window state, provider commands | `%APPDATA%\AgentMonitor\app.json` |
| Secrets | Windows Credential Manager, service name `AgentMonitor` |

To reset one project: close the app, delete `<project folder>\.agentmonitor\`. Add `.agentmonitor/` to that project's `.gitignore`.

## 6. Helper modes of the same binary

Agents and hooks call these; you rarely run them by hand.

```powershell
agent-monitor hook <event>               # used by the generated CLI settings to record agent state
agent-monitor secret list                # names only, never values
agent-monitor secret run NAME -- <cmd>   # runs <cmd> with NAME set in its environment (milestone 6)
```

## 7. Common problems

| Symptom | Likely cause | Fix |
|---------|--------------|-----|
| `link.exe not found` during build | Build Tools missing | Install the C++ workload, reopen the shell |
| Agent terminal shows "command not found" | CLI not on `PATH` for the app | Set the full path of the provider command in settings |
| Agent asks you to log in | CLI not signed in | Run the CLI once in a normal terminal and sign in |
| Tokens, cost, context % show "n/a" | Provider runs on the generic adapter, or hooks were not picked up | Expected for Antigravity for now; for Claude check `agents\<id>\.telemetry\events.jsonl` is growing |
| A temp request stays in `spawn-requests\` | Temps switch is off or the cap is reached | Guardrails screen: turn temps on or raise the cap |

## 8. Rules for agents working on this code

From `D:\Koding\AgentMonitor\CLAUDE.md`: all code in `app\`; never edit `hive\`, `roster.json`, `roster-backups\`; never commit (the user commits); progress notes in `Progress\<agent>-<YYYY-MM-DD>.md`.

## Media crate (`crates\am-media`, milestone 10; workspace member since M10-B03, 2026-11-18)

Needs, besides section 1: CMake, LLVM (libclang), the Vulkan SDK (`VULKAN_SDK` set). Measured on 2026-11-18 (`docs\spike-media.md` 3.2): this PC builds with the GNU toolchain, not MSVC. Build from bash:

```bash
export PATH="/c/msys64/mingw64/bin:/c/Program Files/CMake/bin:$PATH" \
  CARGO_TARGET_DIR='D:\t\am' VULKAN_SDK='C:\VulkanSDK\1.4.363.0' LIBCLANG_PATH='C:\Program Files\LLVM\bin' \
  BINDGEN_EXTRA_CLANG_ARGS='--target=x86_64-w64-windows-gnu -isystem C:/PROGRA~1/LLVM/lib/clang/23/include -isystem C:/msys64/mingw64/include'
cd crates/am-media
cargo build --release -j 1 --features vulkan --example whisper_bench
```

- MSYS2 `mingw64\bin` must be first in PATH (otherwise `cc1.exe` fails silently from bash).
- Use a short `CARGO_TARGET_DIR`: CMake stops at object paths over 250 characters.
- `whisper-rs-sys` 0.15.0 is patched in `crates\am-media\vendor\whisper-rs-sys` (no `/utf-8` on GNU, `lib` prefix for the CMake libraries, static `libstdc++` and `winpthread`; without these the build fails or the first transcription crashes). The `[patch.crates-io]` entry is in the root `Cargo.toml` (patches work only there).
- Check free memory first (at least 3000 MB) and use `-j 1`: an earlier build was killed for low memory.
- Models: `%LOCALAPPDATA%\AgentMonitor\models\ggml-large-v3-turbo.bin` and `ggml-silero-v5.1.2.bin`. Run: `whisper_bench <model> <wav> --vad <silero> --lang en|idenauto|auto [--cpu] [--text]`.

## Recording, speech and voice input in the app (milestone 10; M10-B10, 2026-11-18)

**Cargo features.** `am-engine` has `media` (on by default): the meeting recorder, the speech worker and voice input. `whisper` (the real Whisper engine, builds whisper.cpp), `vulkan` and `cuda` (both imply `whisper`) pass through to `am-media`. A default build has no Whisper: it records and has the speech worker, but with no engine a transcription fails with "not supported". Build the real thing with the build tools above and `--features vulkan` on `am-app`/`am-engine`.

```bash
cargo build -p am-engine -j 2                        # default: no whisper.cpp (tests, daily work)
cargo build -p am-engine --no-default-features -j 2  # "built without recording"
```

**Built without recording** (`--no-default-features`): the app starts and every other screen works. Each meeting command is answered with `Refused("built without recording")`, `VoiceStart` with `Voice(Failed("built without recording"))`, and the Meetings screen shows that one sentence. Test: `cargo test -p am-engine --no-default-features --test meeting_off`.

**First model download.** Open Settings > Recording and speech, pick a model (default `large-v3-turbo`, about 1.6 GB) and press Download. It resumes after a break, is checked by size and SHA-256, and the first recording can start before it ends: the transcription waits and starts by itself. "Use a file I have" points at an existing `ggml` file (never deleted by the app). Nothing leaves the PC: only the download uses the network.

**Where files go.**

| What | Where |
|------|-------|
| Settings | `%APPDATA%\AgentMonitor\media.json` |
| Speech models | `%LOCALAPPDATA%\AgentMonitor\models\` |
| A meeting | `<project>\meetings\<date>_<title>\` (`meeting.json`, `audio.wav`, `video-001.mp4`, `transcript.jsonl`, `transcript.md`, `notes.md`; excluded from git when the project is a repository) |
| A voice input draft | `%TEMP%\AgentMonitor\draftsoice-<time>.wav`; it moves into the floor with the message as an `audio` attachment |

**Notes.** After the transcript a temp named "Meeting notes" is started on that floor (not isolated, outside the temps switch). It uses the provider and model of `media.json` (`notesProvider`, `notesModel`) or the orchestrator's, reports `done` to `user`, and has 20 minutes. The notes check needs `notes.md` with all six sections; "Write notes again" starts a new temp.

**Tests without hardware:** `cargo test -p am-engine --test meeting_flow --test meeting_notes --test voice_flow -- --test-threads=1` (the microphone is a WAV file, the speech model a fake, the notes temp a plain shell).

## Skip permissions (milestone 13)

Each provider and model can run its agents with the provider's skip-permission flag, so the agent does not stop for a permission prompt.

- **First run:** every provider and model is set to skip (true). A model that shows up later also starts as skip.
- **Where to change it:** the Providers screen has one switch per model in the "Skip permissions" section. Changes take effect at once and are kept across restarts. "Reset to defaults" does not touch them.
- **Per agent:** the agent form has three choices: "Use provider setting", "Always skip", "Never skip". Pick "Use provider setting" to follow the provider and model value again.
- **Stored in:** `%APPDATA%\AgentMonitor\app.json`, key `skipPermissions`, with `schema: 1` and a `providers` map (provider, then model, then true or false).
- **Temps and requests:** a temp follows its own provider and model. A spawn or create request can only turn skip off. A request that asks for skip is ignored and logged as `skip_request_ignored`.
- **Existing agents:** keep the choice they had. A floor from before this milestone is migrated once (`skipSchema: 1` in `registry.json`, logged as `skip_migrated`). Its lead is set to "Never skip".
- **When it applies:** a change applies at the next start of each agent. A running agent shows a `*` on its skip badge until it restarts.
- **Flags:** Claude Code uses `--dangerously-skip-permissions`. Codex, Antigravity, Gemini, OpenCode and Cursor use their own flag, set in Providers.

## Realtime meeting assist (milestone 11; M11-B07, 2026-12-16)

Realtime transcribes while the meeting runs and an assistant agent posts suggestions based on the board, chat and fleet of the floor. "After finished" (milestone 10) is unchanged.

**Try it with the demo (no model, no microphone):** `AM_DEMO=1` and run the app. Open Meetings, press Start, pick **Realtime**. A scripted meeting "Weekly sync" plays one step per second: live lines in two languages, topics, suggestions of every kind, a "behind" note, a skipped stretch and a stall at 46 s. Pin, Dismiss, Clear all, Ask (answer after 3 s), Pause, Start again and "Detach" (the suggestions window) all work on the script. The past meeting "Standup" shows the Suggestions tab and the pinned list.

**Try it for real.**
1. Build with the speech engine: `--features vulkan` (or `whisper`) on `am-app`, with the build tools of the Media crate section above. A default build has no Whisper: Realtime then fails to transcribe. The installer and zip from `scripts\package.ps1` have it since 2026-12-17 (`-NoSpeech` leaves it out); packages built before that date do not.
2. Have the model file `%LOCALAPPDATA%\AgentMonitor\models\ggml-large-v3-turbo.bin` (Settings > Recording and speech > Download, or "Use a file I have"). Without it a Realtime start is refused with "the speech model ... is not on this PC".
3. Start a recording and choose Realtime in the dialog. The dialog also picks the assistant (default: the orchestrator's provider and model, or the saved choice in Settings > Meeting assistant) or "Live transcript only", which keeps every word on the PC and starts no agent.
4. The panel shows the live text and the suggestions. "Detach" opens the suggestions window (always on top, see-through, not in the taskbar; place and size are saved in `app.json` key `overlay`). Hiding it from screen sharing is a switch in the settings group, off by default.

**Cargo features.** `media` (default) is needed for Realtime. `whisper`, `vulkan`, `cuda` as in the recording section. **Built without `media`** (`--no-default-features`): Realtime and every assist command are refused with "built without recording" (`MeetingEvent::Refused` for the start, `AssistEvent::Refused` for pause, restart, ask, mark and clear) and the Meetings screen shows that sentence. Check: `cargo check -p am-engine --no-default-features`, `cargo check -p am-app --no-default-features`, `cargo test -p am-engine --no-default-features --test meeting_off`.

**Files of a Realtime meeting** (in the meeting folder): `transcript.jsonl` (live lines, `pass: live`; after the stop the final pass replaces them), `suggestions.jsonl` (suggestion, topic, mark and turn lines), `meeting.json` with a `live` block. The assistant's own folder has `digest.md`. Settings group `assist` is in `media.json`.

**Tests without hardware:** `cargo test -p am-engine --test live_flow --test assist_flow --test assist_updates_flow --test assist_intake_flow -- --test-threads=1` (a WAV file stands in for the sound, a fake worker for Whisper, a plain shell for the assistant). Not covered by tests: a real model on the card, real CLI answers, the delay from sentence to suggestion, the window on a real screen (M11-T02, M11-T03).

## Codex models (hotfix HF-Codex-Models, 2026-12-21)

The Codex model list is live, not fixed. Source: `am-engine/src/codex_models.rs`, `am-core/src/models.rs`; verified in `test-report-hf-codex.md` and `review-hf-codex.md` (second review MERGE-READY).

- **Re-check:** Providers > "↻ Check all" or "Test login" runs `codex debug models` (20 s timeout) and updates the Codex model list. Results are cached for 10 minutes; a check inside that window reuses them.
- **Default model:** if `~/.codex/config.toml` (or `$CODEX_HOME`) has a top-level `model = "..."` that is in the live list, that model is the default. Otherwise the first live model is used. The built-in `gpt-5.1-codex` is used only when no live model is known.
- **Override:** a default you pick and save in Providers is kept across refreshes and restarts. "Reset to defaults" removes it and returns to the dynamic default.
- **Offline fallback:** if `codex debug models` fails or prints nothing, the last `~/.codex/models_cache.json` is used. With no cache, the built-in list applies.

## Remote control bots (M28 / v0.2.3)

Telegram, Discord, and Slack remote control runs in-process inside `am-engine` (`bots/mod.rs`, `bots/service.rs`) with outbound-only connections (no listening port). Full operator and security details are in `docs/connections.md` and `docs/user/connections.md`.

**Where bot data lives:**
- `%APPDATA%\AgentMonitor\bots\connections.json` (HMAC-SHA256 sealed state: cards, grants, cursors, replay keys, sessions, reply routes), `audit.jsonl` (rotating audit log), and `owner.lock`.
- Windows Credential Manager slots `bot/{platform}/{id}/{token|app}` and `bot/local/{hash}/hmac` (separate from `am-helper` secrets; note AMN-205: same-account Windows programs can read Credential Manager).

**Slack Socket Mode (L4):** Slack slash commands use no "Working…" modal and no `views.open` call. Commands received on the live WebSocket are stamped as fresh at receipt and deduplicated by `envelope_id` plus invocation fingerprint (`team:trigger`). Per Slack's Socket Mode design, unacknowledged or disconnect-boundary deliveries may be replayed on reconnect; the 48-hour `seen` table and 300 s age window prevent duplicate execution.

**Offline verification vs. live checks:**
- Automated offline tests use isolated `AM_DATA_DIR`, fake/loopback transports, memory `SecretStore`, and a real `cmd.exe` PTY (no real platform network calls):
  - `cargo test -p am-engine --test m28_independent -- --test-threads=1`
  - `cargo test -p am-engine --lib` (includes `bots::rows::*` and `bots::fixtures::*`)
  - `cargo test -p am-app` (includes `app::bot_tests::*`)
- User-only live verification on real Telegram, Discord, and Slack accounts remains separate and must be run manually by the user (see the checklist in `docs/connections.md#user-only-live-verification-checklist`).

