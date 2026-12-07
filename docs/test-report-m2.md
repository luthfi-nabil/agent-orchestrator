# Test report, milestone 2 (Features 9, 12-15)

Tester, 2026-11-14. Build: `cargo test --workspace` **215 passed, 0 failed**; `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo fmt --all -- --check` clean (private `CARGO_TARGET_DIR`). Live CLI runs: `agy`, `opencode` only (Claude 5-hour quota was 78%, no Claude run). No GUI session was run: UI criteria are checked from code and `am-app` unit tests only, marked "(UI by code)".

## Gaps closed in `am-app` (before testing)
- `allow_api_keys` in `AgentPatch`: already present (`None` keeps the stored value).
- `EngineEvent::LoginChecked` arm: now updates the provider's login state, detail and `login_running` (was an empty arm).
- `god` removed from `RESERVED_IDS` (`screens/form.rs`).
- Floor row: `AgentView.not_logged_in` and `brief_unconfirmed` now map to `Health::NotLoggedIn` / `Health::BriefUnconfirmed` (was always `Ok`); the badge already existed. `login_checking` is not shown (no row state for it).

## Tests added
- `tests/provider_wiring.rs` (+5): not-logged-in blocks the start; logged-in starts; `TestLogin` answers `LoginChecked`; unproven launch brief retries once, ends `brief_unconfirmed`, reported to lead; provider without launch brief gets a Brief queue item with a code that reaches the terminal. The fake provider now has `ignore_brief` and a configurable login result.
- `tests/floors.rs` (+1): three floors; a queue item and a temp request on floor A do not appear on B or C (terminals, queue events, running list); closing B leaves A (with its temp) and C running.

## Results per criterion
| Code | Criterion | Result | How checked |
|---|---|---|---|
| F9.1 | Several folders open, each own orchestrator and floor | PASS | `floors.rs` two and three floors, same agent id on two floors stays apart |
| F12.1 | Held in queue, typed only when idle | PASS | `queue_flow` nothing typed while busy; user prompt typed when idle; paused queue holds |
| F12.2 | Queue visible: order, source, preview, age, state, count on row | PASS (UI by code) | `QueueView` carries all fields (engine tests); `screens/queue.rs` and row count exist; not seen in a window |
| F12.3 | Add, edit own, cancel any, reorder, pause/resume | PASS | `queue_flow` paused-reorder-edit-cancel-resume, `am-core` queue unit tests (edit only user prompts, cancel not delivering, move up/down/top) |
| F12.4 | FIFO, one item per turn, neighbouring agent messages one wake, survives restart | PASS | `queue_flow` batch test, restart test (pause kept, `delivering` back to `queued`), cap 100 |
| F12.5 | Delivery confirmed; failure shows reason, pauses queue | PASS (engine) | `queue_flow` missing proof: one retry, `failed`, queue paused, retry works. Proof by hook and by screen are tested with scripted telemetry and a plain shell only, not a real Claude hook |
| F13.1 | research doc with evidence, unverified marked | PASS | `docs/research-subscriptions.md` exists (M1); not re-audited |
| F13.2 | No API key; variables removed | PASS | `api_keys_are_stripped...` (child env), registry unit test, opt-out per agent |
| F13.3 | Tokens, cost, context from CLI; cost labelled estimate; missing = "n/a" | PARTIAL (UI by code) | "(EST.)" header and "n/a" strings exist in `am-app`; capability record marks token source per provider; not seen in a window; real Claude figures not re-run |
| F14.1 | Tab bar, "+" adds a floor | PASS (UI by code) | `Engine::open_folder`, tab limit 8 tested; `screens/tabs.rs` |
| F14.2 | Switch shows floor, others run, nothing crosses | PASS | `floors.rs` (new three-floor and old two-floor tests) |
| F14.3 | Close stops that floor's agents, confirm when active, reopen | PASS (engine) / UI by code | `close_floor` stops only that floor; reopen restores agents; confirm dialog in `tabs.rs`, not seen |
| F14.4 | Restart restores tabs, order, active tab | PASS | `tabs_order_and_active_tab_survive_a_restart...`, gone folder dropped and reported |
| F15.1 | Create on 7 providers | PASS (registry) | registry unit tests for all 7 adapters; live: `agy`, `opencode`. `gemini`, `codex`, `cursor-agent` not run live |
| F15.2 | Command, flag, default model editable in settings | **FAIL** | See B1: UI edits are written to `providers.json`, the engine reads only `app.json` key `providers` |
| F15.3 | Login check before start; "not logged in" shown, not started | PASS | new engine tests; live: `agy` and `opencode` report logged in. `gemini` live login check blocked on this PC (spike) |
| F15.4 | Ready only after proof; else `brief unconfirmed` and reported | PASS | new engine tests (retry, unconfirmed, report to lead, queue brief with code); live: `agy` proof by screen at 2 s, `opencode` proof by screen and ack file at 2 s |
| F15.5 | Idle/busy for every provider; nothing typed at a permission prompt | PASS (tested set) | `no_text_is_typed_while...permission_prompt`, `provider_screen` units (agy, opencode, gemini sign-in, trust). Real permission-prompt text for agy, gemini, opencode not observed; codex and cursor-agent screens unverified |

Counts: PASS 15 (several UI by code only), PARTIAL 1 (F13.3), FAIL 1 (F15.2), NOT TESTED 0 as whole criteria. Not tested inside criteria: Claude live run, `gemini` login, `codex`, `cursor-agent` (not installed), GUI.

## Bugs (fixed 2026-11-14, worker-m2-fix)
Verification: `cargo test --workspace` all green (+4 tests), `clippy -D warnings` clean, `cargo fmt --check` clean. No Claude run, no GUI session.
- **B1 (F15.2): FIXED.** The UI now saves through `Engine::set_provider_settings`: the engine keeps the map, applies it to open floors at once (`Floor::set_provider_settings`) and writes it to `app.json` key `providers`; `providers.json` is gone from the app. The Providers screen loads from `Engine::provider_settings()`. `ProviderSetting` gained `extraArgs` and `loginCommand`; `extraArgs` is added to the launch line. Only values that differ from the built-in are stored. Verified by `settings_tests::provider_settings_saved_through_the_engine_survive_a_restart` (app.json content, restart, registry shows the saved model and skip flag).
- **B2: FIXED (limit documented).** A second try of a queue item (`attempts > 0`, so the first paste was never proven) first types the provider's `clear_input_keys()` (default Ctrl+U, delete line) and then pastes again. Limit: Ctrl+U on the CLI input is assumed, not verified on Claude, gemini, codex or cursor-agent; a CLI where it does something else overrides `clear_input_keys` (returns `None`). The plain Enter retry (no second paste) is unchanged. Verified: default keys unit test only; the effect in a real CLI is not observable in the fake shell.
- **B3: FIXED.** `Health::LoginChecking` ("checking login", accent badge, not counted as a failure on the tab) is shown on the row while `AgentView.login_checking` is true. Verified by code and build; no GUI session.
- **B4: FIXED.** Test brief sends `EngineCommand::TestBrief`: the engine starts a throwaway agent `brief-test-<provider>` on the front floor with the normal brief, waits for proof (hook, screen, ack, or queue delivery), then removes the agent and answers `EngineEvent::BriefTested { ok, detail }`; the Providers row shows the result. Log in in terminal sends `EngineCommand::LoginInTerminal` with the provider's login command; the engine opens a separate console window (`cmd /c start ... cmd /k`; `x-terminal-emulator` elsewhere). Verified: `test_brief_command_passes_for_a_provider_that_proves_its_brief_and_removes_the_agent`, `test_brief_command_fails_with_a_reason_when_no_proof_comes`. The terminal window itself was not opened in a test. Both buttons need an open folder (they say so otherwise); the test agent shows briefly on the floor.
- **F13.3: FIXED.** Cost shows `$x.xx est.` on the row and in the detail; missing figures show `n/a` (already so). By code; not seen in a window.
- Observed, not a bug: the `agy` ack file was not written by the time of the screen proof (proof came from the screen, as designed).
