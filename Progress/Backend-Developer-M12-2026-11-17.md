# Backend Developer, milestone 12 (2026-11-17)

## M12-B01 done
- `am-core/src/activity.rs` (new): `Record` (unknown fields kept), `mask` (registered secrets + fixed patterns, run before the cut), `short_input`, `files_of`, `fold`, `Entry`/`Detail`/`EntryKind`, `read_records` (skips torn line), `tail_state`, `repair_tail`, `load_page` (by seq), `search`, `files_changed`, `export_lines`.
- `fsutil::append_rotating` + `rotated_name`; `eventlog` now uses it.
- `AgentLayout::activity()`, `activity_old(n)`, `telemetry_events_old()`; settings `activityOn`, `activityInputChars`.
- Tests: `cargo test -p am-core` 190 pass.

## M12-B02 done
- `provider.rs`: `HookExtra`, `TimedTelemetry`, trait method `parse_telemetry_timed` (default; hook time, call id, input JSON, error text, duration, interrupt). `Telemetry` and `parse_telemetry` unchanged, so every old test passes as is.
- `runtime.rs`: `TurnOutcome` gains `tele`, `edges`, `quiet_mode`; `FlightInfo`, `TeleRec`, `TurnEdge`. Edges: screen start/stop (quiet mode), interrupted, exit.

## M12-B03 done
- `am-engine/src/activity.rs`: `Activity` on `Floor`; log tap (`Floor::log` -> `push_log`, exhaustive `tap_rule`); `flush_activity` once per tick in time order; pairing, turn counter, open-entry closing, restart gap, `off` gap, `telemetry-lost` gap, write-failure fault `activity.write` (once per agent).
- Deviation: the router logs one `message` event per recipient with its own id, so a broadcast gives one `msg-out` per recipient (not one with `to` as written).
- Tests: 27 unit tests in `activity.rs`; `cargo test -p am-engine --lib` 169 pass.

## M12-B04 done
- `api.rs`: commands `ActivityLoad`, `ActivityUnwatch`, `ActivitySearch`, `SetActivity`; events `Activity` (with `ActivityPage { entries, has_older, partial, on }`), `ActivityNew`, `ActivityFound`; arms in `Floor::handle`. View type is `am_core::activity::Entry` (+ `Detail` enum per kind).
- Search runs on a helper thread, polled each tick (`poll_activity_search`). Unwatched agents get no event.
- `protocol.rs` (PROTOCOL.md text): a "Files only the app writes" line for `activity*.jsonl` and `.telemetry/`.
- Tests: `tests/activity_flow.rs` (4 through the real engine thread).

## M12-B05 done
- `am_core::activity::cap_telemetry` (20 MB, one older file `events.1.jsonl`); called in `session.rs` before the CLI is spawned; board offset forgotten. Error code `activity.telemetry_cap`.
- Test: restart of an agent with a 21 MB telemetry file (activity_flow.rs); core unit test for the rotation.

Status: full `cargo test -p am-core -p am-engine` run in progress (result below when done).

## Final test run (2026-11-17)
- am-core 191 + core_contract 22 + smoke 1: green. am-engine integration files all green, incl. activity_flow 5/5. queue_flow had one load flake (passes alone, twice).
- Found and fixed a bug of mine: the default `parse_telemetry_timed` dropped non-JSON telemetry lines of providers with their own format (broke queue_flow/clear_flow/composer_extra/forced_delivery/engine_extra, now green).
- Still red, not mine: `error_codes_tests` (`composer.copy` is in errcode.rs but no source raises it; looks like the floor.rs split in progress) and `engine_stopped` (needs `EngineConfig.test_panic`, worker-m9-fix, AMN-25).
- Deviation: a broadcast gives one `msg-out` per recipient (the router logs one `message` event per recipient). M12-T02/T03 are not mine.
