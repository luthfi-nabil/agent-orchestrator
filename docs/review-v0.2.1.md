# v0.2.1 review · AMN-154 · 2026-12-22

**CHANGES-REQUESTED**. Hold the release pending M1–M6 and focused retests. The highest risk is silent deletion of user files during an update or repair.

Reviewed the working tree against HEAD `89315ee`, reading untracked modules directly. This is a static review using the five linked test reports. I did not run a build, a live provider or an installer. Unrelated M26 changes and the separate four-line Clippy cleanup are outside this review. Rust paths below are relative to `crates/`.

## Must-fix

1. **M1 · HFI-2/3/6 · Recursive deletion of unrelated files.** `installer/agent-monitor.iss:103,200,297`. Any existing registration enables recursive deletion of the selected destination's entire docs directory. An update with a different /DIR can erase another project's docs. Even a normal repair erases user additions inside docs. The tester's sentinel outside docs misses this. Reject a mismatched or missing registered path before modifying files, verify installation ownership and remove only obsolete shipped files using a known manifest. Preserve unknown and modified files and avoid traversing reparse points. Test silent update and repair with sentinel files inside both locations and a stale registration.

2. **M2 · HFM-4/8 · OpenCode can replace a good list on failure.** `am-core/src/models.rs:164–176`, `am-engine/src/model_refresh.rs:118–130,165–171`. Exit-zero banner text alone becomes a model and gets persisted and seeded. A Go response containing only ordinary models overwrites the shared live cache at line 124 before returning Failed. Validate provider/model identifiers, ignore diagnostic lines, and publish only after validating the requested subset. Preserve the sibling provider's last good entries when a partial list arrives. Test banner-only, mixed output and missing Go entries against primed caches, disk and skip settings.

3. **M3 · HFM-8 · Offline restart can discard the last successful list.** `am-engine/src/model_refresh.rs:207–219,244–251`, `am-engine/src/codex_models.rs:310–311`, `am-app/src/engine_backend/providers.rs:29–42`, `am-app/src/engine_backend.rs:443–467`. The saved Codex entry is never restored. The CLI's separate cache may be absent or older. OpenCode is restored only under the literal default command. Startup checks can invalidate both caches and replace rows with built-ins when no CLI is available. Restore the last successful catalog for the configured command using a non-secret identifier, retain it on failed checks and surface persistence failures. Restart offline with custom commands, no CLI cache and a saved override. Assert the list, selected default and skip choices after checks settle.

4. **M4 · F13 · Credentials and diagnostics cross the provider boundary.** `am-engine/src/provider.rs:448–454,486–487,548–559`, `am-engine/src/provider_login.rs:558–572`, `am-engine/src/limits.rs:1071–1073,1125–1135,685–704`. The five-name filter leaves other inherited API keys such as OPENROUTER_API_KEY available to probes. A CLI's first stderr line reaches the UI and Codex RPC error text can be saved verbatim in limits.json and the event log. Truncation cannot protect a token near the start. No actual leaked credential was observed. Strip inherited API-key variables across providers and return bounded, sanitized error categories before display or persistence. Test with synthetic sentinel credentials in the environment, stderr and RPC errors, including the no-fallback case.

5. **M5 · M26a A2 · Nested image destinations can still point at the source.** `am-core/src/prd_asset.rs:43–70`. For `[![alt](assets/PRD-1/thumb.png)](assets/PRD-1/full.png)` the outer link sorts first. Advancing the cursor past the entire link skips the inner image. Deleting PRD-1 then breaks the duplicate's thumbnail. Collect and sort just the destination prefix byte ranges before applying edits. Add this case with titles containing literal prefixes and verify both files after source deletion.

6. **M6 · Release version still 0.2.0.** `Cargo.toml:6`, `Cargo.lock:101,121,135,163,170,182`, `installer/agent-monitor.iss:16`, `scripts/package.ps1:45–50`. Packaging this snapshot would produce the previous release name and trigger repair instead of an update. Bump the workspace and installer default to 0.2.1, regenerate the workspace lock entries and verify artifact names and DisplayVersion. This is a release prerequisite even if staged separately.

## Should-fix

| ID | Location | Impact and recommended change |
|---|---|---|
| S1 | `am-engine/src/limits.rs:955–972` | Appending app-server matches the requested command contract for a program plus global flags. A preselected subcommand such as codex exec can interpret it as a prompt. Separate probe arguments from launch arguments, allow known safe global options and use session fallback for incompatible commands. Test a wrapper and an existing subcommand without executing a real turn. |
| S2 | `am-engine/src/limits.rs:1038–1051,1169–1178` | Generic “log in” or “sign in” substrings bypass fallback even for an unrelated error. Prefer a structured authentication code or narrowly matched required-login messages. Test “could not write log in directory” with a valid rollout. |
| S3 | `am-app/src/engine_backend.rs:304–311`, `am-engine/src/model_refresh.rs:209` | An unwinding worker sends no result and leaves the row and Refresh all disabled. Handle thread creation failure and send a terminal failure on unwind. Test a panicking fetch followed by retry. |
| S4 | `installer/agent-monitor.iss:178` | Text sorting places beta.10 before beta.9. Stable numeric versions work. Compare dot-separated prerelease identifiers numerically where applicable or restrict release inputs to stable versions. |
| S5 | `am-engine/src/limits.rs:1074–1079,1141–1149`, `am-engine/src/provider_login.rs:425–427,458–473` | Both paths attach jobs after spawn. If session-job assignment fails, direct child termination alone cannot guarantee wrapper descendants exit. Use a gated launch with confirmed job membership and test a wrapper that leaves a child holding stdout, including assignment failure. |
| S6 | `am-app/src/engine_backend.rs:305–310,321–336,468–485,518–520` | Results carry only provider identity. Changing commands mid-refresh can apply an old catalog to the new command. Tag requests with a configuration generation and discard superseded results. Also distinguish an explicit gpt-5.1-codex choice from a legacy fallback when saving and checking login so only the latter migrates automatically. |

## Acceptance evidence and gaps

- [Codex usage](test-report-hf-codex-usage.md) reports HFU-1–6 passing. The parser maps both formats, clamps percentages and uses rollout timestamps. The guard calls the one-minute turn-end poll. The 20-second read path terminates and waits for the child. The only three messages at `am-engine/src/limits.rs:1026–1030` initialize, acknowledge initialization and read rate limits. No credit redemption path appears.
- [Refresh](test-report-hf-model-refresh.md) covers HFM-1–8 on normal fixtures. Per-provider and bulk controls, forced fetches, Antigravity grouping, verified Gemini support, missing-default labels and new-model seeding are wired. Refresh has its own engine module and cache state. Ordinary explicit defaults survive manual refresh. M2 and M3 extend the failure and restart fixtures beyond the report.
- [Claude](test-report-hf-claude-models.md) covers HFC-1–5. The cache snapshot is read-only, only selected identifiers are published, numeric versions sort within families, dated IDs pass through and 5.6 aliases expand to full CLI IDs. The live byte and mtime check passed. No live model authorization was established. Recheck strict Clippy after the parallel cleanup.
- [Installer](test-report-installer-update.md) exercises HFI-1–6 with a separate test identity and stand-in executable. Registry precedence, repair and downgrade branches, silent mode and Restart Manager are present. MIT text, workspace license, staged LICENSE.txt, wizard license and installed copy agree. Before release verify the real 0.2.0 to 0.2.1 upgrade in an isolated Windows environment, including interactive cancellation, shortcuts and application data. The substitute executable and per-user runs leave real application shutdown and all-users behavior unverified.
- [M26a](test-report-m26a.md) retest supersedes the original title-rewrite failure. The reported A1–A4 functional checks and 1,840 passing regression tests support the ordinary cases. M5 covers overlapping Markdown spans absent from that retest.

## Re-review · AMN-172 · 2026-12-22

**MERGE-READY**. All six must-fix and six should-fix items are fixed. One new should-fix (S7, installer user experience) and two notes, none blocking.

The working tree was read against HEAD `89315ee` (`git diff HEAD` plus the untracked modules). Gates were run by this reviewer with `CARGO_TARGET_DIR=app/target-v021-review2` and `C:\msys64\mingw64\bin` first in PATH. No product code was edited.

### Per-item results

| ID | Result | Evidence (code · test) |
|---|---|---|
| M1 | Fixed | `installer/agent-monitor.iss`: recursive `docs` deletion is gone. `PrepareToInstall` refuses a reparse point anywhere on the path or in the `docs` tree, a mismatched `/DIR` and an unowned registration (unins*.exe/.dat and the exe in the registered folder). `RemoveObsoleteDocs` removes only paths that are in the old `docs-manifest.txt`, missing from the new one, and whose SHA-256 still matches. Unknown and modified files stay. Manifest paths with `..`, `:`, `/`, a leading `\` or a trailing dot or space are rejected. `package.ps1` writes the manifest. I checked that Inno's `LoadStringsFromFile` strips the UTF-8 BOM that `package.ps1` writes (ISCC probe: first line read as `AAAA first`, length 10), so the first manifest entry parses. Evidence: `Progress/fix-inst-2026-12-22.md` (TestMode, sentinels inside and outside docs, stale registration, junction). |
| M2 | Fixed | `am-core/src/models.rs` `parse_opencode_models` keeps only `valid_opencode_model_id` lines. Refresh merges a partial OpenCode result without touching the sibling provider and publishes only after validation. Tests: `opencode_models_output_ignores_banners_and_diagnostics`, `partial_opencode_refresh_preserves_sibling_and_failed_refresh_preserves_disk`. |
| M3 | Fixed | Saved catalogs are restored per configured command, and a restored list never replaces a known one. Tests: `custom_catalogs_restore_without_cli_cache`, `offline_custom_catalogs_keep_saved_default_and_skip_choice`, `hfm_tester` hfm8 restart. |
| M4 | Fixed | `provider.rs` `is_api_credential_var` covers the named list plus any `*_API_KEY`/`*_APIKEY`/`API_KEY`. `session.rs` now always strips inherited credentials. A key set explicitly in the agent's env survives only with the opt-in. Probe, login and RPC errors map to fixed categories before display or persistence. Tests: `every_inherited_api_key_variable_is_stripped_from_a_probe`, `probe_failure_never_returns_stderr_credentials`, `rpc_diagnostic_does_not_leak…`, the `provider_wiring` regression. |
| M5 | Fixed | `am-core/src/prd_asset.rs` collects only the destination-prefix byte ranges, sorts them and then rewrites, so an inner image inside a link is rewritten too. Titles and alt text are skipped. Tests: `nested_image_and_link_rewrite_both_destinations_and_preserve_titles`, engine `m26a` `nested_duplicate_destinations_resolve_after_source_deletion`. |
| M6 | Fixed | `Cargo.toml` workspace version 0.2.1 (license MIT). `Cargo.lock` workspace entries are 0.2.1. `agent-monitor.iss` defaults to `AppVersion` 0.2.1, and `VersionInfoVersion` comes from its numeric part. |
| S1 | Fixed | The probe separates the wrapper prefix from safe global options and falls back to the session log for an existing subcommand. Test: `codex_wrapper_receives_only_the_probe_subcommand`. |
| S2 | Fixed | Login detection uses narrow markers from am-core. Test: RPC error "log in directory" with a valid rollout still falls back. |
| S3 | Fixed | A panicking worker sends a terminal failure, and the row and Refresh all are released. Test: `model_refresh_panic_releases_row_and_allows_retry`. |
| S4 | Fixed | `ComparePrerelease` compares dot-separated identifiers numerically (beta.10 > beta.9), with numeric identifiers below alphanumeric ones and a stable release above a prerelease. TestMode beta.9 → beta.10 update passed. |
| S5 | Fixed | `am-term/src/job.rs` `spawn_gated` creates the process with `CREATE_SUSPENDED`. It assigns the session job, confirms membership with `IsProcessInJob` and only then resumes the thread. Any failure kills the child before it runs and returns an error. Login, probes and Codex app-server use it. Tests: `a_failed_job_assignment_never_lets_the_child_run`, `a_job_that_does_not_hold_the_child_is_refused`, `a_gated_child_runs_inside_its_job_and_the_job_ends_the_tree`, and the pipe-holder wrapper tests. |
| S6 | Fixed | Refresh results carry a configuration generation, and superseded results are discarded. An explicit `gpt-5.1-codex` choice is kept: `settings.rs` sets `default_model_explicit` when the user types a model. Tests: `superseded_refresh_does_not_replace_models_or_seed_skip`, `explicit_legacy_codex_model_survives_check_and_is_saved`. |

### New findings

**Should-fix**

- **S7 · Installer refuses a stale registration with no message.** `installer/agent-monitor.iss` `InitializeSetup`: when the registered folder is missing or unowned (for example, the user deleted the install folder by hand), or `/DIR` does not match, Setup returns False after writing only to the log. In an interactive run, double-clicking the installer then does nothing visible, and there is no way to recover except editing the registry or running the old uninstaller. The refusal itself is right (M1). Fix: when not `WizardSilent`, show a message box that names the registered folder and the fix (run its uninstaller, or remove the stale entry). Optionally, offer a fresh install into the default folder when the registered folder no longer exists at all, since nothing there can be deleted. Not a data-safety risk.

**Notes (no action needed for v0.2.1)**

- `session.rs`: inherited API keys are now stripped even when an agent has the allow-API-keys opt-in. Only keys set explicitly in the agent's env pass. This is consistent with F13 but changes behavior for anyone who relied on a key from the shell environment; mention it in the CHANGELOG.
- `is_api_credential_var` matches `*_API_KEY` names only. Token-style variables (for example `GITHUB_TOKEN`, `HF_TOKEN`) are still inherited by probes. This is outside the F13 wording but worth a later pass.
- `spawn_gated` replaces the command's Windows creation flags (documented). On non-Windows, non-Unix targets `contains` is always false, so the gated spawn always fails there (not a shipping target).
- Interactive installer flows (cancel, shortcuts, all-users, real 0.2.0 → 0.2.1 with the real app running) are still unverified, as in the first review. Do one manual run before publishing.

### Gates (run by this reviewer)

| Gate | Result |
|---|---|
| `cargo fmt --all --check` | pass |
| `cargo clippy --workspace --all-targets -- -D warnings` | pass |
| am-core (lib + integration) | pass: 368 unit, plus integration (2+8+22+3+9+1, 1 ignored) |
| am-term | pass: 24 |
| am-engine lib | pass: 421 (3 ignored) |
| am-engine lib + integration, `--test-threads=1` | pass: 830 in total across 57 test binaries, 0 failed. No timing flakes this run (the two flakes the verifier reported both passed in the serial run). |
| am-app | pass: 618, 0 failed |
