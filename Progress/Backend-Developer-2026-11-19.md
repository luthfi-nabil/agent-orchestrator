# Backend Developer, 2026-11-19: board L1 (usage-limit gate and note flood)

Done (backend only; unit tests green: `cargo test -p am-engine -p am-core --lib`, 241 + 269 passed; workspace `cargo check --tests` clean; target-limitfix deleted).

- Note throttle: `limits.rs` `LIMIT_NOTE_EVERY` 5 min -> 60 min. One shared per-agent key now covers BOTH the pause and the resume note (`note_limit_status`); before, resume notes were unthrottled, so a pause that flapped sent a resume note each time. `resume_from_limit` now takes the clock (`at`).
- 5-minute check: `limit_check_tick` (called at the end of `tick_limits_at`) sends ONE `inform` (wakes the lead) to `lead` every `LIMIT_CHECK_EVERY` = 5 min, only while an agent is held by a limit pause; it lists the agents. New `send_app_inform` in `guard.rs`.
- Start gate: `Floor::start_blocked_by_limit` (limits.rs) + `block_start_by_limit` (session.rs), called first in `start_session`. Blocks when the provider's reading is Ok, a live (not past-reset) window of the model's group is >= pause_pct, unless "Ignore limit" is on. Shown as `start_error` "limit reached (...)", log `limit` level `start-blocked`, fault code `limit.start` (errcode.rs).
- Setting: `am-core/src/ignorelimit.rs` (`IgnoreLimit`, `app.json` key `ignoreLimit`, default off), `EngineConfig.ignore_limit`, `Engine::ignore_limit()` / `Engine::set_ignore_limit(provider, model, bool)`, `Cmd::SetIgnoreLimit` to every floor.
- Tests: `limits_tests.rs` (flood of 500 events in ~0.5 s -> 1 note; 2nd only after 60 min; start refused at limit unless Ignore limit; 5-minute tick; start_session error) and `ignorelimit.rs`.

Not done / for Frontend: the Providers screen toggle ("Ignore limit" beside skip permissions) and the bridge `Backend` method calling `Engine::set_ignore_limit` / `ignore_limit()`. Root cause of the flood in the running build could not be reproduced from code beyond the unthrottled resume path; the running app must be rebuilt.

## Fix round for review findings (L1), 2026-11-19

Tests green: `cargo test -p am-engine -p am-core --lib` 241 + 279 passed; `cargo check --workspace --tests` clean. `target-limitfix2` deleted. Build note: from bash put `/c/msys64/mingw64/bin` first in PATH (GNU toolchain).

- M1: `enforce_limits_at` skips an agent whose provider/model has "Ignore limit" (no pause, no note) and releases an existing `limit` pause (`resume_from_limit`). `Cmd::SetIgnoreLimit` runs `enforce_limits()` at once.
- M2: `block_start_by_limit` (session.rs) now passes `Some(id)` to the fault, notes the lead (throttled 60 min per agent, shared key) and remembers the agent in `limits.refused`. A temp (`spawner.rs` -> `refuse_temp_by_limit`) is stopped, its worktree finished and registry entry removed (no cap slot), the lead gets one note per provider/model per 60 min, and the request fails with the reason (`.reason.txt`). Hire/start requests (`agent_requests.rs`) report "not started yet: ..." (create) or an error (start).
- S1: `start_blocked_by_limit` returns None while `resume_override_until` is in the future.
- S2: `limit_check_tick` does nothing while the lead has a `limit` pause.
- S4: `retry_refused_starts` (in `tick_limits_at`) starts a refused agent again, with its boot prompt, once the gate opens (window reset, Ignore limit, Resume anyway). A user restart goes through `start_session` as before. Temps are not retried (they are removed); the lead is told and asks again.
- S5: a resume note that was throttled is remembered; when no agent is held any more the lead gets one `Limit check: no agents held` inform listing them.
- S3: likely cause was readings wobbling around the threshold (status line vs `/usage`). Fixed two ways: (a) hysteresis, a held agent resumes only below `pause_pct - 5` (`RESUME_MARGIN_PCT`); (b) `on_statusline_limits` saves, logs and enforces only when the windows changed (before: every status line wrote `limits.json` and an event). Not reproduced against the live CLI.
- Documented: the note throttle map, refused list and check clock are in memory only; an app restart or floor reopen sends one fresh note per held agent.
- Tests (limits_tests.rs): Ignore limit while running, releasing a held agent, refused start one note + remembered, temp torn down with no slot and one note, Resume anyway gate, no check while the lead is paused, refused retry, throttled-resume announcement, wobble without flapping, unchanged status line no log churn.
- Not touched: am-app screens. Engine API unchanged (`set_ignore_limit(provider, model, bool)` still wants the canonical provider key).

## L1 re-review fixes (Backend Developer, temp)
- M3: `enforce_limits_at` treats Ignore limit as on when the key from `rec.model` OR from `model_seen` is on (limits.rs). Test `bb2_ignore_limit_by_record_model_holds_when_the_cli_reports_another_id` (seen = `claude-opus-5-5[1m]`, `opus`, empty; and seen-only).
- S6: `start_blocked_by_limit` applies the resume margin while a sibling of that provider holds a `limit` pause (a start at 85-89% is refused beside held agents). Test `bb2_start_gate_agrees_with_the_resume_margin_while_a_sibling_is_held`.
- S7: `refuse_temp_by_limit` notes the lead on every refused request (key per temp id, entry removed after). `a_temp_at_the_limit...` updated (2nd refusal = 2 notes); `bb2_every_refused_temp_tells_the_lead`.
- N4: `resume_margin(pause)` = min(5, pause/2) used for the resume check and the gate; test added.
- Not done (not trivial / harmless): N1 (checked_at save), N2 (gate before worktree), N3 (Restart/Restore refused note).
- Tests: am-engine 288 (+ integration), am-core 241, am-app 362 pass. `chat_flow::an_agent_post_to_the_user_wakes_nobody...` failed once under parallel load, passed on 2 reruns (timing flake, unrelated). Build needs MSYS2 mingw64 first in PATH (GNU toolchain).
