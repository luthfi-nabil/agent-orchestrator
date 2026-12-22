# M26a | PRD templates, duplication and reference images

AMN-139 · 2026-12-21 · Proposed desktop changes to M25. Independent of [M26b](plan-m26b.md). **Wait for user approval of this plan and its mockups before coding.**

## Contracts and flows

Extend `am-engine/src/api/prd.rs` and `api.rs`. Route commands through Floor to dedicated template and asset modules alongside `prd.rs`. Return floor-scoped `PrdEvent` replies with request ID, entity ID and revision, including conflict or refusal with reason. Update Iced through `prd_map.rs`, `fake_prd.rs`, `app/update/prd.rs` and `screens/prd.rs`. Keep drafts, focus and pending operations per window/tab. Ignore stale replies. Screens never open floor files.

### M26a.1 | Reusable templates

1. New PRD offers Built-in Template, Blank and Custom Template. Show saved names and section counts. Preview before creating. Collect fresh metadata and pass the selected template ID and expected revision into M25 creation. Missing or changed template prompts refresh.
2. Manage templates opens the structured section editor for create/edit, rename and confirmed delete. Save current PRD as template uses the visible draft, previews exactly what becomes global and leaves the source untouched. Strip generated title/ID, owner, dates and other generated metadata. Remove image references including reference-style images and their unused definitions, preserve code examples and unrelated prose, and report the removal count before confirmation. No assets travel with templates. Warn that remaining text is shared across projects.
3. Add `am-core/src/prd_template.rs`. Store UTF-8 under `%APPDATA%\AgentMonitor\prd-templates\`, 1 MiB maximum per file. `index.json` holds version and entries `{id,name,sectionCount,sha256}`. Use generated `tpl-<uuid>.md` names, trimmed nonempty case-insensitively unique labels and a revision covering metadata and content. Reject malformed IDs, unsafe paths and corrupt indexes without resetting them.
4. `PrdTemplateList/Open/Save/Rename/Delete` take ID and expected revision for mutations of existing entries. Return `Templates`, `TemplateLoaded` or mutation result and refreshed list. Serialize across processes with a global store lock, re-read under lock, publish body before index via fsutil atomic writes, recover interrupted edits from staged backups. Refresh other floors on change and recheck on modal open. Deleting a template leaves instantiated PRDs intact.

### M26a.2 | Duplicate

List and editor offer Duplicate for every status. Dirty editor offers **Save & duplicate** (wait for matching Saved hash), **Duplicate saved version** (keep original draft focused and show a link to the copy), or Cancel. Failed/conflicting save stops duplication. Guard navigation away from dirty text.

`PrdDuplicate { id, expect_hash, expected_revision }` checks saved bytes, metadata and asset inventory under the same per-floor serialization as create/save/delete. Re-read `PrdIndex`, reserve monotonic `next_id`, skip collisions and never reuse deleted IDs. Keep owner and milestone, suggest “Copy of …”, set Draft and both timestamps to now. Use `sync_metadata_header(..., true)` for the new H1 and metadata. Preserve custom content, line endings and literal examples. Copy the complete validated asset directory including unused images and alt metadata into independent files. Rewrite source asset destinations to the new ID including reference definitions. Leave tasks, board and `composer_prefs` untouched.

Stage under the same volume, recheck source revision before publication, publish assets and Markdown then atomically register in `prds/index.json`. A transaction marker allows recovery of only this operation's unpublished files after failure/restart. Emit `List` and `Duplicated {source,new_id}` only on success. Missing source, unsafe entries or short copy fail visibly without a partial card in the list.

### M26a.3 | Images

* Add Iced `image` in `am-app/Cargo.toml`. Add filtered `attach::pick_images`, reuse `paste_image` on Ctrl+V and route `WindowFileDropped` by originating window before composer dispatch. Only an active PRD editor with a persisted ID consumes images. Preserve text paste and other windows' composer behavior. Clean clipboard scratch files on every outcome.
* Add FloorLayout paths under `.agentmonitor/prds/assets/PRD-N/`. `PrdAssetImport(id, sources)`, `List/Read(id,key,size)`, `RenameAlt/Delete(id,key,revision)` return inventory, per-file errors or bounded pixels. Use generated ASCII basename plus canonical extension, atomic `manifest.json` entries `{key,alt,bytes,sha256}`. Store originals unchanged. Rename changes gallery defaults, existing inline alt stays editable. Confirm delete with reference count including draft, warn about broken references, show missing placeholders. After successful M25 PRD deletion remove its owned directory only, report and retry cleanup failures.
* On a bounded worker verify regular file, signature, actual decoder and extension for PNG, JPG/JPEG, WebP or GIF. Enforce 25 MB/file and 100 MB/PRD (decimal, inclusive) during streaming and recheck total under lock including simultaneous imports. Proposed decode limits are 8192 per axis, 16 MP, 64 MiB decoded per image, first frame only, 256 px thumbnails and a bounded evicting cache. Bound clipboard conversion before allocation too. Never log contents.
* Gallery supports open in-app, rename alt, copy Markdown, insert and delete. Insert at remembered Description or List item caret, escaping brackets/backslashes and flattening alt newlines. Disable without a valid selection. Preserve `![alt](assets/PRD-N/file.png)` byte-for-byte through core `workflow.rs` parse/render, including CRLF and Unicode.
* Add PRD-only resolver to `screens/md.rs` using engine-provided handles. Accept only the exact active ID and a known safe single filename. Reject traversal, encoded separators, alternate streams, absolute/UNC paths, URLs and other floors. At the engine boundary validate directory components and final opened handles, refuse links, junctions, hard links and replacement races for all managed reads/writes/copies/deletes. Invalid images stay inert with alt text. No general Markdown file or network loader.
* Pass optional absolute original-floor asset directory into `am-core/src/prd.rs::format_prd_prompt` from engine queue and chat and update fake parity. Include only when images exist. Update generated PROTOCOL.md via `protocol.rs` for read-only use from isolated worktrees. Revalidate at delivery and preserve M25 no-image prompts.

## Handoff and verification

Planner and Designer use Codex GPT 6.3 Astra. Designer supplies one HTML per screen under `design/` using M25 styling.

- [ ] `prd-new-m26.html` shows all sources, empty/stale catalog and preview.
- [ ] `prd-templates-m26.html` shows management, stripping notice, conflicts and delete.
- [ ] `prd-list-m26.html` and `prd-editor-m26.html` show both duplicate paths, dirty choices, gallery actions, insertion focus, preview, drop, limits, missing and failure states in narrow and detached windows.

After approval Backend (Codex GPT 6.2 Sol) owns A-B1 core, layout and API first, then A-B2 template store and A-B3 asset pipeline before A-B4 duplicate transaction and prompt integration. Frontend (same Sol model) starts after B1 against fakes, owns A-F1 template screens and A-F2 gallery/duplicate flows, then integrates real events. Tester (same Sol model) reports PASS/FAIL per row in `docs/test-report-m26a.md`.

| ID | Required evidence |
|---|---|
| A1 | Create/edit/rename across two floors and restart. Verify stripping, counts, clean instantiation, stale concurrent edit refusal, 1 MiB boundary and delete independence. |
| A2 | Duplicate archived and dirty PRDs both ways. Compare headers, timestamps, paths, unchanged task/pref data and independent deletes. Inject save conflict, interrupted copy and restart. |
| A3 | Exercise all input routes and formats, both caret types, exact round trip, gallery actions and cleanup. Test exact caps and one byte over, malformed/bomb images, link escapes, two windows and no remote fetch. |
| A4 | Queue and chat with/without images reach an isolated worktree with correct paths. Regress M25 board links, editor conflicts, composer paste and M24 workflow parsing. |

From `app` with [run.md](run.md) prerequisites run `cargo build --workspace`, `cargo run -p am-app` on disposable floors, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace -- --test-threads=1`. Include core units, engine `prd_flow`, adapter and FakeBackend tests. Reviewer (Codex GPT 6.3 Astra) checks evidence, isolation and recovery after PASS. Documentation (Anthropic Claude 5.5 Haiku) updates progress at handoffs and user docs. After PASS and MERGE-READY run `powershell -File scripts\package.ps1` with Vulkan Whisper and Inno Setup 6, verify ZIP and installer checksums.
