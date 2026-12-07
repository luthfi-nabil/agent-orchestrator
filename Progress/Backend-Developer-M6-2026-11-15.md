# Backend Developer M6 (worker-m6-backend-4) 2026-11-15

State at takeover: previous temps left am-core attachment.rs, am-engine composer.rs, api.rs fields, queue/message fields, but am-engine did not compile (Floor not wired).

## Done (all B tasks)
- Build fixed: `composer` module declared, `Floor.composer`, QueueAdd/QueueEdit routed to composer_send/composer_edit, poll_copies + Steer hold tracking per tick, QueueView.steer_hold, test call sites updated (queue_flow `errors()` also reads composer refusals).
- B01 formats: attachment record, queue item, message, event kinds (previous temps; render_for_wake now prints attachment lines).
- B02 attachment store: copy on helper thread, limits, refusals, delete on cancel / trim sweep / temp teardown. Fixed a bug: "message over 100 MB" was reported as "over 25 MB".
- B03 Send/Steer + refusals (composer_send, steer_refusal); SteerFailed event with text returned, `steer` event with method + ms (idle/join/interrupt), expired Steer deletes copies.
- B04 Steer per provider: `midTurnInput` + `midTurnSendKey` in ProviderSetting/ProviderInfo and the Provider trait; agy = join + Alt+M one second after Enter; opencode probed on a free model (V) and set to join; Antigravity busy markers (`press up to edit queued messages`, `generating...`, `running command...`).
- B05 file protocol: attachments in outbox messages (copy per recipient, bad path -> outbox/.failed), `delivery: now` honoured for lead only (steer-denied event otherwise), forced message item never merged, PROTOCOL.md text added.

## Tests (CARGO_TARGET_DIR=target-m6be4, --test-threads=1)
am-core 105+22+1 ok; am-engine all suites ok incl. new tests/m6_composer.rs (7) and 2 new provider_registry tests. m5_extra breaker test timed out once under CPU load (frontend building), passed on rerun x3.

## Gaps
- Alt+M key sending is unit-tested only (parse + spec), not driven through a live agy PTY.
- opencode: screen proof of the held line unverified in the engine; fallback is the `interrupt` setting.
- am-app call sites of QueueAdd/QueueEdit need the new fields (worker-m6-frontend-4).
