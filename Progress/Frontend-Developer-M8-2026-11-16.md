# Frontend Developer M8 (card AMN-25), 2026-11-16

Target dir: `CARGO_TARGET_DIR=target-m8fe`, tests `--test-threads=1`.

## Done
- Engine wiring (tiny, in am-engine): `EngineCommand::{WebhookSave, WebhookRemove, WebhookRotate, WebhookReveal, SetAutomationApproval, ReadAutomations}`, `EngineEvent::{Automations, WebhookSecret}`, `AutomationsEvent` + `Floor::emit_automations` (sent when changed, each tick), `Engine::{webhook_port, set_webhook_port}`.
- am-app: `automations.rs` (model, forms, formatting, state), `auto_map.rs`, `fake_auto.rs` (demo store), `screens/automations.rs`, `screens/connections.rs`, `app/update/automations.rs`; sidebar rows live with a count; `main.rs` branch `agent-monitor secret ...`.
- M8-F01 (Missions tab, form, pending banner, approval setting, history pane), M8-F02 (Webhooks tab, address Copy, Reveal 30 s, Rotate with confirm, call history), M8-F03 (Connections: secrets, helper note, listener + port box), build is green.

## Next
- Run tests, M8-F04 (approval entries in Ask me, event log group, queue rows name the automation), start the app.

## Update (usage limit reached)
- M8-F04 done: Ask me rows carry an "automation · <kind>" tag; event log group "automations" (mission, webhook, secret, connection); queue rows name their automation (`auto_map::automation_name`).
- `cargo test -p am-app` (target-m8fe, --test-threads=1): 142 passed, 0 failed.
- Not done: starting the real app by hand to look at the screens (build is green, screens drawn only through code); no engine-level test of the new commands (WebhookSave/Reveal/ReadAutomations, emit_automations); `am-engine` tests not re-run after the api.rs/floor.rs/automations.rs/engine.rs edits (only `cargo build -p am-engine`).
