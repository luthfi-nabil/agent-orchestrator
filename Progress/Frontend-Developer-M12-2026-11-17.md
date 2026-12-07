# Frontend Developer, milestone 12 (Activity tab), 2026-11-17

Done: M12-F01, M12-F02, M12-F03 (interface). `CARGO_TARGET_DIR=target-m12fe cargo test -p am-app -j 4 -- --test-threads=1`: 201 passed.

- F01: `activity.rs` (view types, grouping, filters, paging, cap, export), `activity_map.rs` (engine entry -> view, chips -> kinds), `fake_activity.rs` (full, orchestrator, partial, hooks-silent, empty, unknown entry, live turn), `Backend` methods `activity_load/unwatch/search/set_on`, `EngineEvent::Activity`, `DetailTab::Activity`, state per (floor, agent), watch kept in step in `App::update` (`activity_sync`).
- F02: `screens/activity.rs`: turn rows with expand (running turn open), tool rows, message/delivery/guard/session/gap/unknown rows, stay-at-bottom, "n new" pill, Load older, partial line, off and empty states.
- F03: chips with counts, Failed only, search on loaded entries, Search all history + back, row expand with Copy, Files changed list, Export (jsonl), links to Messages tab and Guardrails, `/` focuses search (added to the F1 sheet).
- Engine: `EngineBackend` maps `ActivityLoad/Unwatch/Search/SetActivity` and the `Activity`, `ActivityFound`, `ActivityNew` events (backend API had landed).
- Dev aid: `AM_DEMO=1 AM_VIEW=activity` opens api-dev's Activity tab. Process starts and stays up; no screenshot checked.

Left: Enter-to-expand by keyboard (iced buttons are not Tab-focusable); search-hit highlighting; a real-engine run (T02); Found results are not re-filtered by the Files chip.
