# Test report, milestone 12 (agent activity log, Feature 20, AMN-28)

Tester worker-m12-tester, 2026-11-17. Debug run: `CARGO_TARGET_DIR=target-test cargo test -p am-core -p am-engine -p am-app -j 4 --no-fail-fast -- --test-threads=1` (log `Progress/m12test-run.log`). Speed on release (`target-t12rel`).

## Automated run
am-app 202, am-core 191 + core_contract 22 + smoke 1, am-engine lib 171, all integration files green incl. `activity_flow` 5/5, `error_codes*` and `engine_stopped` (the worker-m9-fix work has landed). One failure: `guardrails_extra::breaker_all_rules_boundaries_constrain_and_stop` ("5th identical screen turn trips repeat" timed out); it passes alone: load flake, not Activity related. No source file changed.

Added (no source change):
- `crates/am-core/tests/activity_m12.rs`: 500-per-page and "Load older" until the oldest (1300 records: 500/500/300, `has_older` false at the end); a registered secret is in no activity file after rotation; ignored speed test.
- `crates/am-engine/tests/activity_speed.rs` (ignored): 8 hook agents, 20 tool calls a second each.

## Speed (M12-T02, release build, fake provider)
| Figure | Limit | Result |
|---|---|---|
| Open tab, 4 full files (39 MB, 128k records), newest 500 | < 300 ms | 103 ms PASS |
| Search of all history, no match (reads every file) | < 3 s | 325 ms PASS |
| 8 agents x 20 calls/s for 300 s (47.8k call pairs, 95.8k entries seen live) | no slow tick, no engine error | no error, no `activity.*` fault PASS |
| Probe lag, hook written -> `ActivityNew` (proxy for tick + flush; tick time is not readable from outside) | < 2 s (F20.5b) | p50 0.2-0.3 s, p99 0.9-1.4 s, max 1.1 s / 1.9 s in two runs; one earlier 300 s run saw one probe over 2 s near the end. Borderline under that load |

## Per criterion
| Code | Result | Evidence |
|---|---|---|
| F20.1a | PASS | demo agents incl. orchestrator (am-app tests); `activity_flow` |
| F20.1b | PASS | engine unit tests: typed turn, running turn, close; closing within 2 s not timed on a real CLI |
| F20.1c-d | PASS | pairing, failed with error, interrupted not failed (engine unit + `activity_flow`) |
| F20.1e | PASS | out/in records, refused message on the sender with reason (`activity_flow`, unit). Broadcast gives one record per recipient (known deviation) |
| F20.1f | PASS | delivery mapping and single failed record (unit) |
| F20.1g | PASS | files on call, failed call adds none (core + engine + am-app) |
| F20.1h | PASS | breaker, step-down, steer-denied mapped (unit). Budget/limit/pause/resume rely on the mapped-kinds table test `every_event_kind_is_decided` |
| F20.2a-b | PASS | am-app state tests (filters, failed only, turn above matches, expand survives) |
| F20.2c-d | PASS | short input per tool, 2,000 cut and mark (core); 120-char row text (am-app `short`) |
| F20.2e | PASS | patterns + registered secret masked; secret in no file after rotation (new test) |
| F20.2f | PASS | search over fields, oldest rotated file (core); search on a helper thread (`activity_flow`) |
| F20.3a-c | PASS | hook times, screen provider partial, one gap when hooks silent (unit + flow) |
| F20.3d | PASS | am-app: Tools/Files chips off for partial. Wording on screen not seen |
| F20.4a | PASS | one file per agent; `PROTOCOL.md` line |
| F20.4b | PASS | 3 older files kept, 4th absent, seq continues |
| F20.4c-d-e | PASS | restart closes once with a gap, torn line, unknown kind/fields (unit) |
| F20.4f | PASS | switch off writes nothing, on adds a gap (`activity_flow`) |
| F20.4g | PASS | new test (500 pages) |
| F20.4h | PASS | 21 MB telemetry renamed at restart, agent works after (`activity_flow`) |
| F20.5a | PASS | one flush per tick, one `activity.write` fault per agent (unit) |
| F20.5b | PARTLY | closed tab gets no event (`activity_flow`); 2 s met in 2 of 3 long runs, max 1.94 s |
| F20.5c | PASS | speed table above |

## UI
`AM_DEMO=1 AM_VIEW=activity` starts and stays up (window titled "Agent Monitor" after 12 s). Screenshot NOT verified: my capture grabbed another window, so no image was kept. Frontend gaps stay open: Enter-to-expand by keyboard, search-hit highlight, Found results not re-filtered by the Files chip.

## M12-T03 (real CLIs): NOT RUN
No real Claude Code session was driven: the app has no scripted way to start an agent and type a prompt from PowerShell without UI input (SendKeys did not reach the window in M9 either), and a real-CLI engine test was not written. So F20.1/F20.2e/F20.3/F20.4c are proven on fed hook lines (same format the CLI writes), not on live Claude output. Quota used: none. Antigravity, Gemini, Codex, Cursor, OpenCode: not run.

## Totals
Criteria: 20 PASS, 1 PARTLY (F20.5b), 0 FAIL. T03 not run. Failures: guardrails_extra flake only.

## Retest 2026-11-18 (worker-m12-retest)

Run: `CARGO_TARGET_DIR=target-test cargo test -p am-core -p am-engine -p am-app -p am-term -p am-helper --no-fail-fast -j 2 -- --test-threads=1` (no media feature, am-media not built). Exit 0: **904 passed, 0 failed, 2 ignored**. No flakes this run, so no reruns were needed. Log: `Progress/retest-run-2026-11-18.log`.

| Must-fix | Test (all pass) | Result |
|---|---|---|
| M12-1 `mask_patterns` panic on multibyte text | `empty_value_before_multibyte_text_does_not_panic` (every key, `“` `€` emoji), `mask_never_panics_on_random_utf8` | PASS |
| M12-2 open entries not closed after restart | `prepare_closes_open_entries_and_writes_the_gap_without_any_new_input` | PASS |

Limits: I did not run the new tests against the old code (no product-code change allowed, and no pre-fix build was kept). The test inputs are the exact failing strings from the review (`token= “abc”`, empty value then multibyte), so they cover the old panic by construction. The M12-2 test covers `prepare_agent` directly; an `activity_flow` test through `ActivityLoad` was not added, since `Floor::activity_load` calling it was read in the fix notes, not exercised. Still open: M12-T03 (real CLI session), M12-R1 to R12 (in backlog).
