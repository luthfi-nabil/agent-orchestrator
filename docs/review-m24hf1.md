# Code Review — M24-HF1 (Console Window Suppression & File Explorer Test Isolation)

- **Date:** 2026-12-19
- **Task / Card:** `AMN-94` (implementing dev card `AMN-92`, board section `### M24-HF1`)
- **Reviewer:** `m24hf1-review`
- **Specs checked:** `CLAUDE.md`, `.agentmonitor/board.md` (`### M24-HF1`)
- **Verdict:** **MERGE-READY** (0 must-fix, 3 minor non-blocking should-fix)

---

## Must-Fix (0)

None. All 12 changed files were inspected line by line, every `Command::new` / opener / `FloorLayout::new` call across all 5 crates (`am-core`, `am-term`, `am-engine`, `am-app`, `am-media`) was audited, and `session.rs::login_terminal_command` was empirically verified on Windows. No concrete bug or regression was found.

---

## Should-Fix (3, non-blocking)

1. **S1 — Defense-in-depth `cfg!(test)` / `AM_DEMO` guards on remaining OS opener handlers (`crates/am-app/src/app/update/{chat.rs,media.rs,meeting.rs,workflow.rs}`):**
   - No current test dispatches `ChatMsg::OpenAtt`, `ChatMsg::ShowAtt`, `MediaMsg::OpenModelDir`, `MediaMsg::OpenFolder`/`OpenFile`, or `WorkflowMsg::OpenExternal`, so nothing spawns `explorer.exe` or `open::that` today.
   - However, `chat.rs:425` (`open_path_with` when `show == true` on Windows) calls `Command::new("explorer")` directly instead of going through the injected `opener`, `meeting.rs:139` guards `AM_DEMO` but not `cfg!(test)`, and `media.rs:289` / `workflow.rs:175` / `chat.rs:413,447` have neither guard. Adding `cfg!(test) || AM_DEMO` guards (matching `window.rs:50`) would protect future UI tests from accidentally opening File Explorer or external apps.
2. **S2 — Test-only `git` calls in `am-engine` integration tests & pre-existing `%TEMP%` cleanup:**
   - `crates/am-engine/tests/engine_flow.rs:99,543` and `crates/am-engine/tests/floors.rs:306,318` still construct `Command::new("git")` without `CREATE_NO_WINDOW` / `Stdio::null()`. Because integration test binaries are console-subsystem processes running inside `cargo test`'s console, they do not pop up windows, so this is non-blocking; matching `teardown.rs:918-931` keeps test helpers uniform.
   - Pre-existing tests in `crates/am-engine/src/git.rs` (`floor_dir_is_excluded_once_and_non_repos_are_left_alone`, `worktree_with_leftovers_keeps_branch`, `untouched_worktree_drops_branch`, `repo_without_commit_fails_cleanly`) do not remove their `am-git-*` / `am-excl-*` scratch directories (none create `%TEMP%\.agentmonitor`).
3. **S3 — Minor redundancy & unit test symmetry:**
   - `limits.rs:937-938, 986-987` and `provider_login.rs:76, 82` set `stdin(Stdio::null())` and call `crate::hide_console(&mut cmd)` immediately before delegating to `provider_login::run_captured`, which applies both again (`provider_login.rs:421-424`). Harmless and self-documenting, just slightly redundant.
   - `crates/am-app/src/fake.rs::provider_version_command` has no standalone unit test (it is exercised indirectly by `FakeBackend::new()`), unlike `am-engine::lib::tests` and `git::tests`.

---

## File-by-File Inspection (All 12 Changed Files)

1. **`app/crates/am-engine/src/lib.rs` (`hide_console`, lines 111–144):**
   - Clean `pub(crate) fn hide_console(cmd: &mut std::process::Command)` setting `CREATE_NO_WINDOW = 0x0800_0000` under `#[cfg(windows)]` and `let _ = cmd;` under `#[cfg(not(windows))]`. Verified no caller sets any other `creation_flags` that could be overwritten. Cross-platform unit test `hide_console_command_runs_non_interactively` is clean.
2. **`app/crates/am-engine/src/git.rs` (`git_command`, `git()`, `have_git()`):**
   - Centralizes `Command::new("git")` with `-C <repo>`, `args`, `Stdio::null()`, and `crate::hide_console(&mut cmd)`. `git()` and all worktree operations (`create_worktree`, `finish_worktree`) flow through `git_command`. `tests::have_git()` also applies `Stdio::null()` + `hide_console`, and `git_command_runs_non_interactively_with_hidden_console` cleans up its temp repo.
3. **`app/crates/am-engine/src/limits.rs` (`run_usage_command`, `run_opencode_go_once`):**
   - Both apply `Stdio::null()` + `crate::hide_console(&mut cmd)` and strip API-key env vars before passing to `run_captured(cmd, POLL_TIMEOUT)`.
4. **`app/crates/am-engine/src/provider_login.rs` (`SystemRunner::run`, `run_captured`):**
   - `run_captured` (line 421–424) enforces `Stdio::null()`, piped stdout/stderr, `crate::hide_console(&mut c)`, and Windows Job Object containment for all callers (`SystemRunner::run`, `run_shell`, `run_stdout`, `limits.rs`, and unit tests).
5. **`app/crates/am-engine/src/session.rs` (`login_terminal_command`, lines 647–701):**
   - On Windows, applies `Stdio::null()` and `crate::hide_console(&mut c)` to the outer `cmd /c` wrapper invoking `start "Log in" cmd /k {command}`.
   - **Empirical Windows verification:** Tested via Win32 `CreateProcessW` reproducing the exact release GUI subsystem (`#![windows_subsystem = "windows"]`) + Rust `Stdio::null()` + `CREATE_NO_WINDOW` state (`dwFlags = STARTF_USESTDHANDLES`, `hStdInput = NUL`, `hStdOutput = NULL`, `hStdError = NULL`, `dwCreationFlags = 0x08000000`). Result: outer `cmd.exe` exited cleanly (`EXIT=0`) with no extra console flash, while the inner `cmd` spawned by `start` received a real console window (`GetConsoleWindow() != 0`) and valid console handles (`GetFileType == 2` / `FILE_TYPE_CHAR` and `GetConsoleMode == True` on stdin, stdout, and stderr). The login terminal remains fully visible and interactive.
   - Non-Windows path (`x-terminal-emulator`) and unit test `login_terminal_command_wraps_expected_shell` are intact.
6. **`app/crates/am-engine/src/teardown.rs` (lines 918–938):**
   - Both `Command::new("git")` calls in `close_drains_inflight_teardown_and_worktree` now apply `Stdio::null()` and `crate::hide_console`.
7. **`app/crates/am-engine/src/provider.rs` (lines 1235–1268):**
   - `generic_launch_uses_command_or_name` now isolates its `FloorLayout` into `std::env::temp_dir().join(format!("am-eng-generic-{}", std::process::id()))` and cleans it up at the end of the test.
8. **`app/crates/am-engine/src/provider_registry.rs` (lines 945–972):**
   - `tests::launch` now isolates each call into `am-reg-launch-{pid}-{seq}` (using an `AtomicU64` sequence counter so parallel tests cannot collide) and cleans up the directory before returning `spec`. Verified no caller reads files on disk inside that temp folder after `launch()` returns.
9. **`app/crates/am-app/src/fake.rs` (`provider_version_command` / `run_provider_checks`, lines 924–979):**
   - Extracts `provider_version_command(prog)` using `CREATE_NO_WINDOW` + `Stdio::null()` on Windows and direct `Command::new(prog)` + `Stdio::null()` on non-Windows. Suppresses console flashes in both `AM_DEMO=1` and `am-app` tests (`FakeBackend::new()`).
10. **`app/crates/am-app/src/screens/about.rs` (`open_folder_with`, `open_folder`, lines 45–70, 151–174):**
    - Cleanly factors existence checking into `open_folder_with(p, opener)` and delegates `open_folder(p)` to it (`explorer` on Windows, `xdg-open` on non-Windows). Unit test `open_folder_with_checks_existence_before_invoking_opener` verifies missing-path short-circuit and existing-path dispatch without spawning `explorer.exe`, and removes its temp dir.
11. **`app/crates/am-app/src/app/update/window.rs` (`Message::OpenDataFolder`, lines 46–57):**
    - Guards `Message::OpenDataFolder(i)` with `if cfg!(test) || std::env::var_os("AM_DEMO").is_some()` -> `screens::about::open_folder_with(p, &|_| Ok(()))` else `screens::about::open_folder(p)`. Preserves path-existence feedback (`about_note`) in tests and demo mode while calling the real opener in production.
12. **`app/crates/am-app/src/app/clear_dialog_tests.rs` (lines 217, 371–413):**
    - Existing test `every_screen_and_every_m9_dialog_draws_with_demo_data` now exercises `Message::OpenDataFolder(0)` safely under the `cfg!(test)` guard.
    - New regression test `open_data_folder_validates_path_without_launching_explorer` verifies `open_folder_with`, `Message::OpenDataFolder(0)` on an existing `.agentmonitor` (no error note, no Explorer spawn), and `Message::OpenDataFolder(0)` after removal (`"does not exist"` in `about_note`), cleaning up its isolated temp dir.

---

## Answers to Review Questions (1–4)

### 1. Any remaining non-interactive `Command::new` calls in production code omitting `CREATE_NO_WINDOW`?
**No.** Audited every `Command::new` across `am-core`, `am-term`, `am-engine`, `am-app`, and `am-media`:
- **All non-interactive runtime spawns have `CREATE_NO_WINDOW` (`0x0800_0000`) + `Stdio::null()`:** `am-engine/src/git.rs:7`, `limits.rs:936,983`, `provider_login.rs:73,424,503,544`, `session.rs:650` (outer `cmd /c` wrapper), and `am-app/src/fake.rs:929`.
- **Remaining production `Command::new` calls are intentionally excluded:**
  - `am-app/src/screens/about.rs:64` (`explorer` / `xdg-open`) and `am-app/src/app/update/chat.rs:425` (`explorer /select,...`): interactive user-triggered File Explorer launches (`explorer.exe` is a Windows GUI-subsystem binary and never allocates a console).
  - `am-engine/src/secrets.rs:351` (`run_command`): executed only inside console helper `am-helper.exe secret run NAME -- <command>` invoked by agents inside their PTY, where inheriting the caller's console/stdio is required.
  - `am-engine/build.rs:8,16`: build-time only.
  - `am-term/src/session.rs:111`: uses `portable_pty::CommandBuilder` on ConPTY (`conhost.exe --headless`), never pops up a console window.

### 2. Could `hide_console` break non-Windows (`#[cfg(not(windows))]`) or `--no-default-features`?
**No.**
- **`#[cfg(not(windows))]`:** `use std::os::windows::process::CommandExt;` is strictly inside `#[cfg(windows)]` blocks in `am-engine/src/lib.rs:115`, `am-engine/src/session.rs:649`, and `am-app/src/fake.rs:927`. `hide_console` silences `unused_variables` via `let _ = cmd;` under `#[cfg(not(windows))]`. Unit tests in `lib.rs` and `session.rs` branch cleanly on `if cfg!(windows)`.
- **`--no-default-features` (`media` disabled):** `hide_console` and every single modified file/function are unconditional (none gated on `feature = "media"`). In `window.rs:50`, `if cfg!(test)` is a runtime `bool` branch rather than `#[cfg(test)]`, so `screens::about::open_folder` remains live to `rustc`/`clippy` across all build targets and feature combinations (zero `dead_code` warnings).

### 3. Does `Message::OpenDataFolder` still actually open File Explorer in normal production builds?
**Yes.** In release or normal dev runs (`cfg!(test) == false`) with `AM_DEMO` unset (`std::env::var_os("AM_DEMO").is_none()`), `window.rs:50–54` executes `screens::about::open_folder(p)`, which checks `p.exists()` and spawns `explorer <dir>` on Windows (`xdg-open <dir>` on non-Windows). The `std::env::var_os("AM_DEMO").is_some()` check matches the existing convention across `am-app` (`main.rs:103,123`, `app.rs:83,167`, `meeting.rs:139`).

### 4. Could any test still create `%TEMP%\.agentmonitor` or spawn real `explorer.exe` / `open::that`?
**No (for all current tests).**
- Verified `%TEMP%\.agentmonitor` does not exist on disk.
- Audited every `FloorLayout::new` across all 5 crates: every test uses an isolated subdirectory under `std::env::temp_dir()`. The two offenders (`provider.rs:1236` and `provider_registry.rs:953`) are now isolated and cleaned up. All `am-app` tests calling `app.open_path(std::env::temp_dir())` run against in-memory `FakeBackend` (`fake/backend.rs:216–249`), which never touches disk.
- `Message::OpenDataFolder` is guarded under `cfg!(test) || AM_DEMO`, so `clear_dialog_tests.rs:217,394,403` never spawn `explorer.exe`.
- Audited every remaining `explorer` / `open::that` / `open::that_detached` site (`chat.rs`, `media.rs`, `meeting.rs`, `workflow.rs`): no current test dispatches those messages (and `chat.rs` tests use `open_path_with(..., show = false, mock_opener)`). Hardening those handlers with `cfg!(test) || AM_DEMO` is noted as non-blocking **S1**.

---

## Verification Scope

- **Checked:** Full line-by-line inspection of all 12 changed files; workspace-wide static audit of `Command::new`, `creation_flags`, `hide_console`, `open::`, `explorer`, `FloorLayout::new`, and `AM_DEMO`; `%TEMP%\.agentmonitor` absence check; live Windows Win32 `CreateProcessW` probe verifying `login_terminal_command` console creation and `CONIN$`/`CONOUT$` handles.
- **Not run (per brief):** Full `cargo test` / `cargo clippy` suites (running in parallel under `m24hf1-test` / `AMN-93`).
