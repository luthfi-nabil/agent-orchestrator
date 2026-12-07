# Frontend Developer, milestone 9 (hardening) — 2026-11-17

Build folder `app/target-m9fe`. Test: `CARGO_TARGET_DIR=target-m9fe cargo test -p am-app -j 4 -- --test-threads=1`.
Order followed: behaviour tasks first (F03, F02, F06, then F04/F05), structural refactors (F00, F01) last because they move code only.

## M9-F03 errors in the UI — DONE
`faults.rs` (state: newest 50 per floor, toast 8 s, details, drawer, engine-stopped, recovery line), `screens/faults.rs` (red banner, bottom strip with agent + text + Details + "⚠ N errors" badge, drawer), bridge events `Fault`, `EngineStopped`, `Recovered`; adapter maps them and drops the duplicate text `Error`. Event log group "app" gains kinds `error` and `recovery`. Demo backend has a `fault` helper. Tests: 3 in `faults.rs`.

## M9-F02 UI backlog — PARTLY DONE
Done: M3-R5 (`AnswerAskChecked` with the question's `askedAt`), M3-R6 (Resend button for "not sent"), M3-R7 (draft kept until the engine shows the answer; gives up after 6 s and keeps it), M3-R11 (column choice and deps already existed; sender and proof label shown), M4-R11 (UI lock on `capabilities` removed), R4.4 (UI uses the core rule), M4-R17 (handoff sorted by `touched`, same key as the trim), R4.3 (paused queue: "Clear without a summary?" wording and button), M2-R8 (note on Providers). Tests: 3 in `ask.rs`, 2 in `memory.rs`.

## M9-F06 providers and skills — DONE
`ProviderConfig.skills_dir` saved through `ProviderSetting`; Providers screen "Skills folder" row (Verified / Unverified / Not supported, note with CLI version and date); Skills tab: install, Browse and path off with the note when `install_allowed` is false, listed skills tagged "not loaded by this CLI". Custom provider mid-turn input and send key were already editable on the Providers screen (steer panel) and save with the provider.

## M9-F04 keyboard — PARTLY DONE
`shortcuts.rs` (parse, sheet list, jump match), `F1` sheet and `Ctrl+K` jump dialogs (`screens/shortcuts.rs`), `Ctrl+1..9`, `Ctrl+N`, `Ctrl+L` (composer has an id), `Ctrl+Shift+E` errors drawer, `Tab` / `Shift+Tab` move focus between text boxes; the terminal lets only `Ctrl+1..9`, `Ctrl+L`, `Ctrl+Tab` through, other keys stay the CLI's (`term.rs`); the update ignores non-terminal shortcuts while a terminal has focus. Existing `Ctrl+T/W/Tab`, `Ctrl+Shift+F`, `Esc` kept. Tests: 5 in `shortcuts.rs`, 3 in `app.rs`.
Not done (Iced limit): buttons, rows and tabs are not keyboard-focusable widgets in Iced 0.14, so there is no focus ring and Tab reaches text boxes only; arrow keys inside lists, `Alt+←/→` on the board and `Shift+F10` are not built. H6a stays open: reported to god as a gap.

## M9-F05 empty/error states, window state, About, recovery — PARTLY DONE
Done: `empty_state` helper with the one fill button on agents (none / filter), skills, event log filter, missions, webhooks, secrets, questions, board column, memory; recovery notice with Show (event log, app group); About dialog (version, commit, build date, data folders with Open; `AM_GIT_COMMIT` / `AM_BUILD_DATE` stamps are read with `option_env!`, backend told); version in the window title; window size, position and maximised state saved to `%APPDATA%\AgentMonitor\window.json` (UI-owned, app.json keeps one writer), position off every screen dropped, minimum size 1100 x 700 (`winstate.rs`, 4 tests).
Not done: sidebar width (the sidebar has no drag handle); the "Retry" button on a screen whose data cannot load (only the board has a read-error line, no retry command exists in the engine).

## M9-F00 / F01 refactors — IN FLIGHT (stopped for shutdown)
Done: crate-level `allow(dead_code)` removed from `main.rs`; 17 dead functions deleted (chat, composer, engine_backend, fake_chat, model, screens/chat, term).
Build state: UNKNOWN / maybe broken. Three of the deleted items are used by tests and must come back as `#[cfg(test)]`: `Target::key` (composer.rs, impl Target), `EngineBackend::with_config` (engine_backend.rs), `DemoChat::agent_post` (fake_chat.rs, signature `pub fn agent_post(&mut self, from:&str, tag:Tag, body:&str, work:Option<&str>) -> Vec<ChatNote>`: make post via `base(&id, from, &["user"], tag, "", body)`, set work/unread/q Open for Question, push, return `[ChatNote::Post(self.view(&p)), self.live_unread()]`). My re-add script `hive/agents/worker-m9-frontend/readd.py` may have partly applied (check for duplicates). Then `cargo build -p am-app --tests`.
Left dead-code warnings to fix: `floor` field of `EngineEvent::Recovered`, `ThreadScrolled(bool)` payload (chat.rs), `Sending.steer`, `queue_live` (model.rs), `TermSnapshot.cols`, theme `mode` and `kind_temp_weak`.
Not started: split of `app.rs` (~2200 lines), `engine_backend.rs` (~1950), `model.rs` (~1850), `guard_m5.rs` (1095); `fake.rs` shrink (M9-F01); M9-F07 (waits for review findings).
Last green: 167 tests passed before the dead-code removal (`CARGO_TARGET_DIR=target-m9fe cargo test -p am-app -j 4 -- --test-threads=1`). `AM_DEMO=1` start not checked.

## Session 2 (temp worker-m9-frontend-2)
M9-F00 restored 3 test-only items + 3 more removed by the script (PauseReason::parse, LimitStatus::parse/reason, Cell::plain) as #[cfg(test)]. 167 tests green.
M9-F00 dead-code warnings fixed (0 warnings, tests+build). M9-F01: app.rs split into app/state.rs, app/view.rs, app/clear_dialog_tests.rs (813 lines left); engine_backend.rs split into engine_backend/{map,providers,tests}.rs. 167 green.
M9-F01: model.rs -> model/{queue,providers,board,memory,eventlog,guard}.rs; screens/guard_m5.rs -> guard_m5/{limits,budgets,breaker,tests}.rs. 167 green, 0 warnings.
M9-F01: fake.rs 3122 -> 1971 lines (fake/{term,seed,tests}.rs). AM_DEMO=1 starts (window "Agent Monitor 0.1.0 (dev)" alive after 8 s). Final: 167 tests green, 0 warnings. Left: M9-F07 (waits for review); H6a, sidebar width, Retry button (see above).
