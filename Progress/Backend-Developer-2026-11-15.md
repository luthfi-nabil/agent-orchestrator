# Backend Developer, 2026-11-15 (worker-trust-fix, card AMN-23)

**Done:** F15.6 trust dialog. New `am-engine/src/trust.rs` (lost-update-safe merge of `hasTrustDialogAccepted` for both folder spellings, backup, retry on mtime/size change), wired into `floor.rs` before launch for `claude`; `EngineConfig.trust_folders` (default on) and `claude_config_path` (fixture override). Plan note added under Feature 15 in `docs/plan.md`.
**Tests:** `cargo test -p am-engine -- --test-threads=1` green (57 unit incl. 5 new, plus all integration files; provider_wiring 15 incl. 2 new).
**Next:** UI toggle for `trust_folders` in settings (frontend); persisting it from `app.json` in `Engine::start_with_state`.
