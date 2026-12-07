# Spike: Agent Monitor engine on Linux (2026-11-19)

Scope: spike only. No product code changed. Built on a copy of `am-core`, `am-term`, `am-engine`, `am-helper` (am-app and am-media removed, `am-engine` without the `media` feature) in `rust:1-bookworm` (Docker, Rancher Desktop), `-j 2`, memory limit 3 GB. The copy lives in the scratchpad; the target dir is a Docker volume. WSL Ubuntu exists but has no cargo, so Docker was used.

## 1. Result

The four crates **compile for Linux with 0 errors and no source change** (the workspace already has `cfg(not(windows))` stubs). Test suite: **658 passed, 11 failed, 2 ignored** (671 tests, all targets). All 11 failures are in tests and none is shown to be a product bug: 6 are Windows-only fixtures, 1 is an artifact of my copy, 4 depend on how `sh -i` prints into the screen (cause UNVERIFIED).

**Two real blockers for a server build:**
(a) secrets are silently lost on Linux (keyring has no backend, section 5);
(b) process-tree kill is a no-op on Linux (section 4).
More in section 3: provider login has no window on a server, and there is no single-instance lock.

Counts (passed/failed): am-core lib 231/1; am-core tests 33/1 (+1 ignored); am-engine lib 191/1; am-engine integration: automations_commands 5/1, engine_extra 22/1, engine_flow 13/1, memory_extra 9/1, provider_wiring 11/4; all other engine targets pass (activity_flow 5, board_* 26, chat_flow 23, clear_flow 5, composer_* 16, floors 10, forced_delivery 4, guardrails_* 10, queue_flow 8, skip_permissions 7, and more); am-term 9/0; am-helper 0 tests. Meeting tests count 0 because `media` is off. Not run: am-media, am-app.

## 2. Test breaks (file:line, cause, fix, effort)

| # | Test | File:line | Cause | Fix | h |
|---|------|-----------|-------|-----|---|
| 1 | `appstate::tests::automation_keys_default_and_roundtrip` | am-core/src/appstate.rs:369 | `norm()` (l.94-106) lower-cases only on Windows; the test compares `D:\Proj\X` with `d:/proj/x/`. Linux paths are case-sensitive: behaviour right, test wrong. | gate the assertion with `cfg!(windows)` | 0.25 |
| 2 | `f16_8e_audio_attachment_is_kept_but_not_listed_in_the_prompt` | am-core/tests/meeting_m10.rs:206 | Fixture is a Windows path string `C:\x\voice-...wav`; on Linux `file_name` is the whole string, so `starts_with("voice-")` fails (attachment.rs:85-101). | build the path with `PathBuf::from("x").join(...)` | 0.25 |
| 3 | `error_codes_tests::every_code_is_raised_by_source...` | am-engine/src/error_codes_tests.rs:83,105 | Reads `../am-app/src`, missing only in my copy. Not a Linux problem. | none | 0 |
| 4 | `a_webhook_secret_is_shown_only_after_reveal...` | tests/automations_commands.rs (waits "secret event", common/mod.rs:116) | Uses the real `KeyringStore`; the mock store keeps nothing (section 5). | fixed by the secret store in section 5 | in 5 |
| 5 | `two_messages_are_printed_in_one_wake_oldest_first` (engine_extra.rs:58), `note_does_not_wake` (engine_flow.rs:64) | tests use `sh -i` (common/mod.rs:26-29) | They look for wake text on the visible 24-row screen. Hypothesis, UNVERIFIED: dash answers each wake line with "not found", so the subject scrolls off the screen. Other wake tests pass. | test provider = a tiny script that prints what it reads (`cat`), not a shell | 3 |
| 6 | `clear_summary_timeout_gives_up_...` | tests/memory_extra.rs:202 | queue item stays `delivering`; same `sh -i` fixture (UNVERIFIED) | same as 5 | in 5 |
| 7 | 4 brief tests: `f15_4_unproven_...`, `brief_passed_at_launch_...`, 2 x `test_brief_command_...` | tests/provider_wiring.rs:178, 675 | The `Launchy` fake depends on `sh` echo (provider_wiring.rs:75). The "no proof" case reports `ok: true`: probably the pty echoes the brief itself (UNVERIFIED). | same as 5 | in 5 |

Experiment: replacing `sh -i` by `bash --norc --noprofile -i` made it worse (more failures in the 5 touched targets; readline and bracketed paste differ). Different tests failed between two runs, so some are timing-flaky under load (UNVERIFIED which).

## 3. Windows code that compiles but does the wrong thing on Linux (static review plus the runs)

| Place | What | Fix | h |
|-------|------|-----|---|
| am-engine/src/secrets.rs:24-51 and Cargo.toml `keyring features=["windows-native"]` | mock store on Linux (section 5) | `FileSecretStore` | 6 |
| am-term/src/job.rs:121-141 | `SessionJob` and `assign_app` are stubs (None/false): no tree kill, no kill-on-exit (section 4) | process group kill | 4 |
| am-engine/src/provider_login.rs:94-103 (and 82-85, 414-421) | `login_terminal_command` runs `x-terminal-emulator`, absent on a server. Subscription logins (URL or device code) must run in a PTY the web front end shows. | reuse `PtySession` for login and stream it | 8 |
| trust.rs:22-35 | writes both `D:\x` and `D:/x` keys; Linux key is the plain path. HOME fallback is fine. | add POSIX spelling | 1 |
| am-core appstate.rs:108-114, limits.rs:18-25, media.rs:288-297, am-engine applog.rs:16 | `APPDATA` else `$HOME/.config/AgentMonitor`: works; in Docker `HOME` must be a volume | add `AM_DATA_DIR` override | 1 |
| am-engine/src/provider.rs:307-345 | `.cmd` shim logic is Windows-only; on Linux `which` finds the npm bin directly. Whether `agy` and `cursor-agent` ship for Linux: UNVERIFIED. | none | 0 |
| provider.rs:452 | `replace('\\', "/")` on hook paths; harmless | cfg(windows) | 0.25 |
| am-engine/src/helper.rs:34-36 | double-quoted command for `secret run`; `$` and backticks expand on Linux | single quotes on unix | 0.5 |
| am-engine/src/single_instance.rs:98-106 | off Windows `acquire` always returns First, no lock: two servers on one data dir both run | `flock` on `<data>/app.lock` (fs4 is already a dependency) | 1 |
| media.rs:1087-1119, session.rs:504-513, skills.rs:483-486, job.rs | have `not(windows)` branches | none | 0 |
| tests with `cmd.exe`, `powershell.exe`, `zoom.exe`, `C:\Program Files` (provider_wiring.rs:50,73; helper.rs:65; protocol.rs:242; provider.rs:842-861) | gated or pass | none | 0 |

## 4. portable-pty, vt100 and process-tree kill on Linux

- **portable-pty 0.9.0** (nix 0.28, libc): `openpty`; the child gets `setsid` and `TIOCSCTTY`, so it is a session leader and its pgid equals its pid. Spawn, read, write, resize, scrollback and inject-then-Enter all passed (am-term 9/9).
- **vt100 0.18.1**: pure Rust, platform independent; scrollback test passes.
- **Kill today** (`PtySession::kill`, am-term/src/session.rs:388-408): the job is None on Linux, so it calls `ChildKiller::kill` on the direct child only. Measured with `am-term/tests/kill_tree.rs` (in the copy): after `kill()` is the grandchild still running? A plain background child: **dead** (the kernel hangs up the foreground group); B `setsid` child: **ALIVE**; C child with `trap '' HUP`: **ALIVE**; D `nohup` child: **ALIVE**. Agent CLIs start helpers such as MCP servers and dev servers, so orphans will survive a stop.
- **Proposal**: keep `pgid = child pid`; on stop `kill(-pgid, SIGTERM)`, wait about 2 s, then `kill(-pgid, SIGKILL)` (libc or nix, in the `not(windows)` branch of `job.rs`; `active_processes` = count of `/proc/*/stat` with that pgid). For app crash or exit: start the CLI under `setpriv --pdeathsig KILL` or run a reaper, because portable-pty gives no `pre_exec` hook (UNVERIFIED). For children that call `setsid`: **cgroup v2** `cgroup.kill` (Linux 5.14+) in a delegated subtree: systemd `Delegate=yes`, or Docker with a writable cgroup namespace (UNVERIFIED). Recommend the process group first (4 h); cgroups as an option (+6 h, UNVERIFIED).

## 5. Secrets without a keyring

`keyring` 3.6.3 is built only with `windows-native`; on Linux its default is the **mock store** (keyring lib.rs:255-280). Measured in the container: `set_password` returns `Ok(())` and a new `Entry` returns `Err(NoEntry)`. `secret set` looks fine and the value is gone: silent loss. A server has no Secret Service or D-Bus; the `linux-native` (keyutils) feature is kernel memory, lost at reboot and not shared into Docker.

Proposal (6 h): implement the existing `SecretStore` trait (secrets.rs:15-21) as `FileSecretStore`: one `secrets.json` in the data dir, file mode 0600, folder 0700, atomic write (am-core has one), values encrypted with an AEAD (ChaCha20-Poly1305) whose key comes from env `AM_SECRET_KEY`, or a credential file (Docker secret `/run/secrets/...`, systemd `LoadCredential=`), else a 0400 key file beside it; no plain-text fallback. The name list stays in `app.json`, masking and `secret run` stay as they are. On Linux, refuse to start the secrets feature when the store would be the mock.

## 6. Effort summary

| Item | h |
|------|---|
| Test fixes 1, 2 (0.5) and a fake CLI for 5-7 (3) | 3.5 |
| FileSecretStore plus startup guard | 6 |
| Process group kill, `/proc` counting, tests | 4 |
| Login in a PTY for the server UI | 8 |
| flock single instance | 1 |
| Data dir override, trust spelling, helper quoting | 2.5 |
| Linux CI job (`cargo test -j 2`; the engine tests take about 4 min) | 2 |
| **Total, without cgroups** | **about 27 h** |
| cgroup kill (optional, UNVERIFIED) | 6 |

## 7. Not done, unverified

- am-media and am-app were not built on Linux (the recorder needs PipeWire/Pulse and screen capture; out of scope for a server first version).
- Real provider CLIs were not run on Linux: install and login flows UNVERIFIED. Claude Code is said to refuse `--dangerously-skip-permissions` as root (from memory, UNVERIFIED): the Docker image should use a non-root user.
- Causes in section 2 rows 5-7 are hypotheses.
- `cargo check --target x86_64-unknown-linux-gnu` was not needed because Docker worked.
