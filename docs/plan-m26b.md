# M26b | Workflow drift and AI review

AMN-139 · 2026-12-21 · Desktop extension of M24-HF2, independent of [M26a](plan-m26a.md). **User approval of this plan and its mockups precedes implementation.** All APIs below are proposals.

## M26b.1 | Choose which workflow to keep

Keep `FloorLayout::saved_config_md()` at `.agentmonitor/savedconfig.md` as master. In `am-engine/src/workflow.rs::scan_workflow` preserve missing-only replication, provider reach and the sidebar flag. Separately compare each local `AGENTS.md`, `CLAUDE.md` and `.claude/CLAUDE.md` against master, including both Claude locations when present. Exclude ancestors and Gemini. Without a master retain M24 setup. Never treat unreadable, invalid UTF-8, over 1 MiB or unsafe files as empty.

* Compare stable snapshots of raw bytes with full-resolution filesystem times. Alert only for `root.mtime > master.mtime && root.sha256 != master.sha256` and an undismissed pair. Equal times, touches and identical later replicas stay quiet. Add `WorkflowStatus.drift[]` with target, actual name, times and hashes. Use `WorkflowDriftPreview(target,revision)` for bounded side-by-side `diff_hunks` with master left, changed file right, line numbers and EOL indicators. Show all candidates with independent selection.
* `WorkflowResolve { action, source, destinations, expected }` takes typed targets and expected existence, hashes and mtimes for every affected file. Re-read before mutation and each replacement. Refuse stale state with fresh preview. Reject arbitrary paths, reparse points, links, alias collisions and out-of-floor handles. Use fsutil atomic writes per file. Return `WorkflowEvent::Resolved` with each outcome, rescan and refresh reach. On partial failure list remaining mismatches and allow explicit retry even if updated master time suppressed the alert. Never silently overwrite dirty buffers or diverged siblings via normal Save.

| Action | Confirmed effect |
|---|---|
| Use new (filename) | Preview chosen bytes into master. Offer individual sibling diffs and opt-in replication, unchecked by default. Leave source unchanged. List any remaining differences after rescanning. |
| Keep old (savedconfig.md) & re-sync | Name all drifted destinations and show overwrite diffs. On confirmation copy master bytes to each confirmed destination, never change master. |
| Keep old (leave root untouched) | Persist only selected `(target,root_sha256)` pairs in floor-local `.agentmonitor/workflow-drift.json`. Clear obsolete entries on observed change/removal. Restart or touching identical content keeps dismissal. |

Add versioned state via layout, default absent fields, preserve unknown keys and write atomically. Keep dismissals independent of M24 setup dismissal. Closing the dialog does nothing. Before a resolution affecting a dirty editor offer save and refresh preview, discard explicitly, or cancel. Warn about running agents per M24.

## M26b.2 | Review with AI

### Selection and lifecycle

1. Always offer **Review with AI** in Workflow. Also surface a prominent callout for dirty master, successful save/adoption or new external master hash. Remember last observed hash per floor to detect offline changes. Capture previous bytes in memory when available. With no baseline label a full-file review. Never initiate a review automatically.
2. Choose saved master, unsaved master diff against loaded base, AGENTS, either Claude location or a current drift diff. Show exact outbound text, provider disclosure and cancel before sending. Reuse Settings live catalog/default resolution, login status and usage windows. Warn at any window ≥90%, label stale/unknown, disable logged-out or unavailable combinations. Remember last provider/model in locked `app.json` extra keys and revalidate on reopen. No silent model substitution.
3. Add `api/workflow.rs` types and `EngineCommand::WorkflowReviewStart {request,target,expected_hashes,draft,provider,model}`, `WorkflowReviewCancel {run_id}` and `WorkflowReviewLast`. Engine rebuilds and verifies input, checks login and model, bounds input and rejects a second run per floor. New `workflow_review.rs` owns worker/channel state polled from tick. Emit floor-scoped `WorkflowEvent::Review` with run ID and Preparing, Running, Completed, Cancelled, Unavailable or Failed. Ignore late results. Cancel, floor close, shutdown or 240 s deadline terminate the entire process tree, reap and clean private scratch before releasing the slot.

### Enforce isolation before starting any reviewer

Backend must first prove a deny-by-default execution boundary on supported Windows hosts. Proposed implementation uses a dedicated AppContainer without broad filesystem access, with explicit grants only for approved runtime dependencies, isolated subscription session and private disposable scratch. Require effective denial of host project and floor access including aliases, all other floors, real profile/config writes, inherited handles, privileged brokers and host tool/server IPC. If these guarantees cannot be established, disable that adapter. Use a kill-on-close Job Object with no breakout for lifetime control. A job alone does not restrict file access.

* Use a clean working directory outside the project, no shared mounts, host hooks, MCP, plugins, shell wrappers, skip-permission flags or writable host credentials. Pass only selected text as untrusted data via stdin and capture bounded stdout or a single private output file. Resolve trusted executables, pass structured arguments with `CREATE_NO_WINDOW`, allowlist environment, strip API keys via provider helpers and limit network to authenticated subscription transport. No general network or host tool access. Require provider-specific isolation and login probes before enabling a combination.
* Board-specified candidate invocations follow. Verify installed version, stdin, auth and isolation after approval. Plan mode, CLI flags and instructions alone cannot enforce this boundary.

| Adapter | Arguments |
|---|---|
| Claude | `claude --model <m> --tools "" -p --output-format text` |
| Antigravity | `agy --no-server --model <m> --mode plan --disable-slash-commands --output-format text --print-timeout 240s -p` |
| OpenCode / Go | `opencode run --standalone --archived --model <m> --format default` |
| Codex | `codex exec --model <m> --sandbox read-only --skip-git-repo-check -o <private-out.md> -` |

* Gemini, Cursor and custom may use a short-lived review temp only under the same verified boundary. Reuse `meeting_notes.rs` lifecycle ideas with private output, no project cwd, floor identity, queue, router, requests or outbox privileges. Compare input hashes afterward to mark stale. Never restore snapshots over concurrent edits. **If isolation or safe subscription auth is unavailable, launch nothing**, explain why, retain draft and local diff, and offer an explicitly selected supported model. Never retry as an ordinary temp.

### Result and draft safety

Request Markdown sections for issues, conflicting rules, provider reach and suggestions. Show deterministic M24 reach separately. Render output inertly, with no file loads, remote content or actions. Reject invalid UTF-8, oversized output (1 MiB), timeout and nonzero exit. Persist only last successful report via atomic `.agentmonitor/workflow-review.json` containing target, source/base/draft hashes, provider, model, time and Markdown. Warn that reports can quote private text. Keep previous result on failure and surface persistence errors. Log only IDs, durations and outcome codes.

Enable **Apply suggested rewrite to draft** only for one complete, nonempty fenced block tagged `workflow-rewrite` containing a valid full document within the cap and an unambiguous target. For drift require explicit destination selection. Recheck source and current editor revision, disable stale results, show proposed vs current diff and require confirmation before replacing a dirty draft. Preserve undo and original save hash. Only normal M24 Save can write workflow files, with existing conflict and replica controls.

## Handoff and acceptance

Planner and Designer use Codex GPT 6.3 Astra. Designer extends M24 styles under `design/` with keyboard, narrow and detached-window states.

- [ ] `workflow-drift-m26.html` shows sidebar alert, three dated rows, diff, sibling checkboxes, confirmations, dirty conflict and partial retry.
- [ ] `workflow-review-m26.html` shows all callouts, target/input preview, login and quota, unavailable isolation, running/cancel, last report, stale result and rewrite diff.

After approval Backend (Codex GPT 6.2 Sol) owns B-B1 core snapshots, layout and API, B-B2 drift resolution and B-B3 isolation probes. B-B4 runner and report persistence depend on B1 and B3. Frontend (same Sol model) starts after B1 with `workflow_map.rs`, `fake_workflow.rs`, per-tab `app/update/workflow.rs` and `screens/workflow.rs`. B-F1 handles drift and B-F2 handles review, then integrate against real events. Tester (same Sol model) records PASS/FAIL per row and provider availability in `docs/test-report-m26b.md`.

| ID | Required evidence |
|---|---|
| B1 | Cross older/equal/newer times with equal/different bytes, missing/invalid inputs, three simultaneous changes, touch and save replication. Verify existing sidebar, reach and Gemini behavior. |
| B2 | Exercise every resolution, opt-in siblings, restart dismissal then changed hash, stale edits, unsafe paths, cancelled confirmation and injected partial failure. Compare bytes for every target. |
| B3 | Exercise dirty, post-save, external and manual reviews, exact outbound diff, remembered/removed models, logged-out state, 89/90% warnings, busy floor, independent floors, timeout and cancellation without orphan processes. |
| B4 | In disposable fixtures have reviewer and child attempt writes, renames and deletes through direct and linked paths, read unrelated files and issue floor requests. Require actual access denial and unchanged sentinels. Force failed isolation and prove zero launches. Report blocked adapters explicitly. |
| B5 | Restart restores last success. Malformed, multiple and stale rewrites cannot apply. Valid rewrite changes only draft until confirmed Save. Concurrent edits survive. Check redacted logs and scratch cleanup. |

From `app` follow [run.md](run.md), run `cargo build --workspace`, `cargo run -p am-app` on disposable projects, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace -- --test-threads=1`. Include workflow flow tests, fake CLI, Windows isolation and FakeBackend tests. Reviewer (Codex GPT 6.3 Astra) requires PASS and real isolation evidence for enabled adapters. Documentation (Anthropic Claude 5.5 Haiku) updates progress at handoffs and documents supported combinations. After PASS and MERGE-READY run `powershell -File scripts\package.ps1` with Vulkan Whisper and Inno Setup 6, verify portable ZIP and installer checksums.
