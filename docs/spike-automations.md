# Spike M8-B00: keyring, tiny_http, secret run (2026-11-16)

Code: `crates/am-engine/examples/m8_spike.rs` (`cargo run -p am-engine --example m8_spike`). Crates: `keyring 3.6.3` (feature `windows-native`), `tiny_http 0.12`.

| Point | Result |
|-------|--------|
| 1. keyring across processes | PASS. A value saved by one process was read by a second process of the same user and deleted; after the delete the read fails. No extra build feature besides `windows-native`. The store stays behind the `SecretStore` trait. |
| 2. tiny_http on `127.0.0.1` | PASS. Server on a helper thread, request handed over a bounded channel, `202` answered. A connection to the PC's network address (192.168.0.4) on the same port was refused. |
| 3. child exit code and stdio | PASS for a plain child: output and error text pass through (inherited handles), exit code 7 returned unchanged. Inside a pseudo-terminal the child inherits the same console handles, so the pass-through is the same; not run inside a real agent terminal (left to M8-T03). |

No point failed, so no crate changes. Dependencies added to `am-engine`: tiny_http, keyring, hmac, sha2, subtle, getrandom, base64.
