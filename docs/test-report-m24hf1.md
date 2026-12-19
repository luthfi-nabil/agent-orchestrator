# Test report M24-HF1 (Hotfix: Console/PowerShell & File Explorer `.agentmonitor` popups), 2026-12-19, card AMN-93

Tester: `m24hf1-test`. Build dir: `D:\Koding\AgentMonitor\app\target-m24hf1-test` (deleted on completion).  
No product or test files were modified.

## Result: PASS (all formatting, workspace & no-media clippy, `am-app --bins`, `engine_flow`, `floors`, single-threaded `am-engine --lib`, static `Command::new` audit, `%TEMP%\.agentmonitor` absence checks, and Explorer/foreground-window non-interference checks passed; one parallel-load timing flake observed in `am-engine --lib` when run without `--test-threads=1`)

---

## 1. Formatting, Lints & Automated Test Suites

All commands ran in `D:\Koding\AgentMonitor\app` with `PATH` prepended with `C:\msys64\mingw64\bin` and `CARGO_TARGET_DIR=D:\Koding\AgentMonitor\app\target-m24hf1-test`:

| Check | Command | Outcome | Counts / Notes |
|---|---|---|---|
| Formatting | `cargo fmt --all -- --check` | **PASS** | exited 0 |
| Workspace lints | `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** | exited 0 (0 warnings) |
| No-media lints | `cargo clippy -p am-engine --no-default-features --all-targets -- -D warnings` | **PASS** | exited 0 (0 warnings) |
| `am-engine` unit (parallel) | `cargo test -p am-engine --lib` | **FLAKE (1 timing fail)** | **372 passed, 1 failed, 0 ignored** (`runtime_tests::five_genuine_busy_to_idle_screen_turns_with_identical_tail_trip_repeat` panicked at `runtime_tests.rs:253` `Active` vs `Idle` under parallel PTY load; see Defects / Notes) |
| `am-engine` unit (single-threaded) | `cargo test -p am-engine --lib -- --test-threads=1` | **PASS** | **373 passed, 0 failed, 0 ignored** |
| `am-app` unit/UI | `cargo test -p am-app --bins` | **PASS** | **529 passed, 0 failed, 0 ignored** |
| `am-engine` integration | `cargo test -p am-engine --test engine_flow --test floors -- --test-threads=1` | **PASS** | `engine_flow`: **15 passed, 0 failed**; `floors`: **10 passed, 0 failed** (total **25 passed, 0 failed**) |

---

## 2. Targeted Hotfix Verifications

### 2.1 `%TEMP%\.agentmonitor` Isolation Verification
Checked `Test-Path "$env:TEMP\.agentmonitor"` (`C:\Users\Luthfi\AppData\Local\Temp\.agentmonitor`) before and after test execution:
- Before any test runs: **`False`** (absent)
- After `cargo test -p am-engine --lib` (both parallel and `--test-threads=1`): **`False`** (absent)
- After targeted `am-app` tests and full `cargo test -p am-app --bins`: **`False`** (absent)
- After `cargo test -p am-engine --test engine_flow --test floors -- --test-threads=1`: **`False`** (absent)

Verified test isolation in `crates/am-engine/src/provider.rs:1236` (`am-eng-generic-<pid>`) and `crates/am-engine/src/provider_registry.rs:956` (`am-reg-launch-<pid>-<seq>`), plus cleanup via `remove_dir_all`.

### 2.2 No `explorer.exe` Spawn / No Foreground Window Steal (`am-app`)
Verified via Win32 `GetForegroundWindow()` and `Get-Process explorer` PID snapshots:
- **Direct test binary execution** (`target-m24hf1-test\debug\deps\agent_monitor-4e3cc09cc9d2e1c4.exe`, zero compile delay):
  - `every_screen_and_every_m9_dialog_draws_with_demo_data --exact`: **PASS** (`EXIT=0`), `HWND` unchanged (`593042` -> `593042`), `explorer.exe` PID list unchanged (`10108`).
  - `open_data_folder_validates_path_without_launching_explorer --exact`: **PASS** (`EXIT=0`), `HWND` unchanged (`593042` -> `593042`), `explorer.exe` PID list unchanged (`10108`).
- **Full `cargo test -p am-app --bins` (529 tests):** **PASS**, `explorer.exe` PID list unchanged (`10108` before, mid, and after). *(Note: during an earlier `cargo test` run that spent 11.53s recompiling `am-engine`/`am-app`, the active desktop user briefly focused another window `67606` between runs and returned to `593042`; direct binary runs confirmed neither targeted test alters the foreground window.)*
- Verified guard in `crates/am-app/src/app/update/window.rs:50`: `Message::OpenDataFolder` uses `screens::about::open_folder_with(p, &|_| Ok(()))` whenever `cfg!(test) || std::env::var_os("AM_DEMO").is_some()`.

### 2.3 Static `Command::new` Audit (`am-core`, `am-term`, `am-engine`, `am-app`, `am-media` `src/`)
Scanned all `.rs` files under `app/crates/{am-core,am-term,am-engine,am-app,am-media}/src` for `Command::new`:

| Crate / File | Line | Context | Purpose | `CREATE_NO_WINDOW` / `hide_console` | Verdict |
|---|---|---|---|---|---|
| `am-engine/src/git.rs` | 7 | Non-test (`git_command`) | Runs `git -C <repo> ...` for worktree creation/cleanup | Yes (`crate::hide_console(&mut cmd)` + `Stdio::null()`) | **PASS** |
| `am-engine/src/limits.rs` | 936 | Non-test (`poll_via_usage_flag` / usage poll) | Runs provider CLI `/usage` poll | Yes (`crate::hide_console(&mut cmd)` + `Stdio::null()` + `run_captured`) | **PASS** |
| `am-engine/src/limits.rs` | 983 | Non-test (`run_opencode_go_once`) | Runs `opencode` usage limits poll | Yes (`crate::hide_console(&mut cmd)` + `Stdio::null()` + `run_captured`) | **PASS** |
| `am-engine/src/provider_login.rs` | 73 | Non-test (`SystemRunner::run`) | Non-interactive login status check | Yes (`crate::hide_console(&mut cmd)` + `Stdio::null()` + `run_captured`) | **PASS** |
| `am-engine/src/provider_login.rs` | 503, 507 | Non-test (`run_shell`) | Non-interactive single-line shell probe | Yes (via `run_captured` at line 424: `crate::hide_console` + `Stdio::null()`) | **PASS** |
| `am-engine/src/provider_login.rs` | 544 | Non-test (`run_stdout`) | Non-interactive CLI stdout probe | Yes (via `run_captured` at line 424: `crate::hide_console` + `Stdio::null()`) | **PASS** |
| `am-engine/src/session.rs` | 650 | Non-test (`login_terminal_command` Windows) | Outer `cmd /c start "Log in" cmd /k <command>` wrapper | Yes (`crate::hide_console(&mut c)` + `Stdio::null()` on outer `cmd /c`; inner `start "Log in" cmd /k` is intentional interactive login window) | **PASS** |
| `am-engine/src/secrets.rs` | 351 | Non-test (`run_helper` CLI subcommand) | `am-helper.exe secret run NAME -- <cmd>` runs child synchronously in caller's CLI session inheriting stdio | N/A (CLI helper subcommand running in caller's terminal, not GUI background spawn) | **PASS** |
| `am-app/src/fake.rs` | 929 | Non-test (`provider_version_command` Windows) | Demo/FakeBackend `cmd /C <prog> --version` check | Yes (`CREATE_NO_WINDOW = 0x0800_0000` + `Stdio::null()`) | **PASS** |
| `am-app/src/app/update/chat.rs` | 425 | Non-test (`open_path_with`) | User-clicked attachment "Show in folder" (`explorer /select,<path>`) | N/A (interactive GUI File Explorer launch, injected/bypassed in tests via `open_path_with`) | **PASS** |
| `am-app/src/screens/about.rs` | 64 | Non-test (`open_folder`) | User-clicked About "Open" folder (`explorer <dir>`) | N/A (interactive GUI File Explorer launch, bypassed under `cfg!(test) \|\| AM_DEMO` in `window.rs:50`) | **PASS** |

*(Also checked `#[cfg(test)]` `Command::new` sites: `am-engine/src/lib.rs:130`, `git.rs:205`, `teardown.rs:918,926` all call `hide_console`; `provider_login.rs:766` passes to `run_captured` which calls `hide_console` at line 424. Zero non-interactive console spawns omit `CREATE_NO_WINDOW`.)*

---

## 3. Defects / Notes

1. **Pre-existing parallel-load timing flake (non-blocking, outside M24-HF1 scope):** `am-engine` test `runtime_tests::five_genuine_busy_to_idle_screen_turns_with_identical_tail_trip_repeat` (`crates/am-engine/src/runtime_tests.rs:253`) failed 1/373 when `cargo test -p am-engine --lib` ran with full parallelism (`sleep(120ms)` vs parallel PTY shell startup output age), and passed cleanly (**373/373**) when re-run with `--test-threads=1`.
