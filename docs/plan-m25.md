# Milestone 25: PRD Creator/Editor, PRD Development Mode & Board/Plan PRD Linkage

Card `AMN-108`. Written 2026-12-20 by the Planner (`m25-plan`).
Scope: `am-core`, `am-engine`, `am-app` (+ generated `PROTOCOL.md`). No `web-app` parity unless requested.
Evidence base: `.agentmonitor/board.md` (`## M25`), `AGENTS.md`, `app/docs/architecture.md`, `app/docs/plan-m24.md`, and direct inspection of live `am-core`, `am-engine`, and `am-app` source modules.

**Review gate:** Wait for the user to approve this plan and the Designer's three mockups (`app/design/prd-editor-m25.html`, `app/design/composer-prd-mode-m25.html`, `app/design/board-plan-prd-m25.html`, shared `app/design/styles-m25.css`) before any Backend or Frontend code starts.

---

## 1. Goal, Scope, and Milestone Packaging

Milestone 25 introduces **Product Requirements Documents (PRDs)** as first-class parent epics per project folder, closing the loop between specifying what to build, prompting agents/orchestrators to build it, and tracking execution on the Board and Plan:

1. **PRD Creator & Editor per folder (`M25.1`):**
   - Multiple PRDs per project folder (`PRD-1`, `PRD-2`, ...) stored under `<project>\.agentmonitor\prds\` with monotonic auto-incrementing IDs, status lifecycle (`Draft` / `Active` / `Done` / `Archived`), metadata (`owner`, `targetMilestone`), atomic writes, 1 MiB / UTF-8 guard, and SHA-256 disk-conflict protection.
   - Creation **From template** (pre-filled with 12 industry best-practice sections) or **Blank** (add from the 12-section recommended catalog and/or custom sections).
   - Structured Markdown editing cleanly reusing `am-core::workflow` parsing/rendering (`#`, `##`, `###` sub-sections, List vs Description modes, `"Kept as written"` verbatim preservation, byte-exact round-trip for untouched sections, Markdown preview, and line-diff conflict compare) without modifying or breaking `workflow.rs`.
2. **PRD Development Mode in Composer (`M25.2`):**
   - Prompt-injection mode selector in the composer: **Normal** (exact existing behavior, zero bytes added) vs **PRD development** (pick target PRD in the current folder; clear empty state + `+ Create PRD` link when none exist).
   - Engine-side prompt wrapper injection at delivery time (`try_deliver` / `chat_post`) carrying `prd_id: Option<String>` on `QueueItem` and `EngineCommand::QueueAdd` / `ChatPost` — keeping Queue previews, Queue Edit, Prompt History (`prompt-history.json`), Cancel/Restore (`ResendCancelled`), and `SteerFailed` restoration completely clean of boilerplate headers.
   - Persisted per floor and agent (plus `"chat"`) in `.agentmonitor/prds/index.json`, safely handling archived/deleted PRDs and strictly isolated across Main (Floor, Detail, Chat), Pop-out, and Moved Floor windows (M24b).
3. **Board & Plan PRD Linkage (`M25.3`):**
   - Backward-compatible optional `prd: Option<String>` (`skip_serializing_if = "Option::is_none"`) on `am_core::board::Card` in `tasks.json`, editable via `CardPatch` (`EngineCommand::BoardEdit`) and settable on `EngineCommand::BoardCreate`.
   - Updated `PROTOCOL.md` documenting `.agentmonitor/prds/`, `"prd": "PRD-N"` on `tasks.json` cards, and the `PRD-N` milestone reference convention in `board.md`.
   - **Task Board (`screens/board.rs`):** When PRDs exist, surfaces PRDs as parent epic tickets (summary strip with progress e.g. `3/8 done`, filter by PRD or Unlinked, `Columns | By PRD` view toggle, PRD badges on cards, assign/change/clear PRD in Card Detail and New Card modal). Clean & minimal when no PRDs exist.
   - **Plan (`screens/plan.rs`):** When PRDs exist, surfaces the folder's PRDs alongside `board.md` with linked ticket counts/progress, matched `board.md` milestone headings, and quick actions (`Open / Edit`, `View cards`, `Ask lead to plan…`).

### Packaging Recommendation: One Milestone (M25)

Ship M25 as **one cohesive milestone** rather than splitting into M25a/M25b:
- All three pillars form one end-to-end user workflow (`Create PRD` → `Prompt in PRD dev mode` → `Track epic progress on Board & Plan`).
- Total backend scope is clean and self-contained (~1,200–1,600 LOC across `am-core` and `am-engine`), testable in one unified integration suite (`prd_flow.rs`), avoiding double Tester/Reviewer/installer cycles.
- Execution runs in **2 parallel stages** (Stage 1: Backend lands `am-core` + `am-engine` API shapes; Stage 2: Backend finishes engine & flow tests in parallel with Frontend, with Frontend optionally split into two clean passes `F1` PRD screen/bridge/fake + `F2` Composer/Board/Plan). See **OQ5** in Section 10 for user confirmation.

---

## 2. Core Data Formats and Pure Rules (`am-core`)

All pure PRD metadata types, catalog definitions, templates, ID normalization, prompt-injection formatting, and `board.md` milestone matching live in a new module **`app/crates/am-core/src/prd.rs`** (pure and synchronous, zero processes, zero UI, zero new external crates).

### 2.1 On-Disk Storage Layout (`am-core/src/layout.rs`)

Add path helpers to `FloorLayout`:
- `pub fn prds_dir(&self) -> PathBuf` → `<project>\.agentmonitor\prds`
- `pub fn prd_index(&self) -> PathBuf` → `<project>\.agentmonitor\prds\index.json`
- `pub fn prd_file(&self, id: &str) -> PathBuf` → `<project>\.agentmonitor\prds\{id}.md` (e.g., `PRD-1.md`, `PRD-2.md`)

**Why `PRD-<N>.md` (stable filename without title slug)?**
- Renaming a PRD's title updates `index.json` and the `# ` heading without ever breaking absolute paths already referenced in queued prompts, `board.md`, agent `handoff.md`, or external editor tabs.
- Eliminates Windows path-length, illegal-character, and slug-collision edge cases.
- Because `<project>\.agentmonitor` is already excluded via `.git/info/exclude` (`git::exclude_floor_dir`), PRDs stay cleanly per-folder without creating untracked git noise (see **OQ1**), while remaining directly readable by every agent — including isolated git worktree temps (`temp/<id>`) — via absolute path.

### 2.2 Metadata Schema & Index (`am-core/src/prd.rs`)

- **Size cap:** `pub const MAX_PRD_BYTES: u64 = am_core::workflow::MAX_FILE_BYTES;` (1 MiB, UTF-8 required).
- **ID format:** `PRD-<N>` where `<N>` is a positive base-10 integer (`1`, `2`, ...).
  - `pub fn normalize_prd_id(raw: &str) -> Option<String>`: trims whitespace, checks case-insensitive `PRD-<digits>` (`digits > 0`), returns canonical uppercase `Some("PRD-1")`, or `None` for empty/invalid strings.
  - `next_id` in `index.json` starts at `1`, monotonically increases, and **never reuses deleted IDs** so historical references in logs, `board.md`, or `tasks.json` never collide with a newly created PRD.

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrdStatus {
    #[default]
    Draft,
    Active,
    Done,
    Archived,
}

impl PrdStatus {
    pub const ALL: [PrdStatus; 4] = [
        PrdStatus::Draft,
        PrdStatus::Active,
        PrdStatus::Done,
        PrdStatus::Archived,
    ];
    /// True when the PRD can be targeted in Composer PRD Development Mode (OQ3).
    pub fn is_targetable(self) -> bool {
        matches!(self, PrdStatus::Draft | PrdStatus::Active)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdMeta {
    pub id: String,                          // e.g. "PRD-1"
    pub title: String,                       // e.g. "User Authentication & SSO"
    pub file: String,                        // e.g. "PRD-1.md" (relative to prds/)
    #[serde(default)]
    pub status: PrdStatus,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub target_milestone: String,            // e.g. "M26" or "v0.3.0"
    pub created_at: String,                  // ISO 8601 UTC
    pub updated_at: String,                  // ISO 8601 UTC
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PromptInjectMode {
    #[default]
    Normal,
    PrdDev,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposerPrdPref {
    #[serde(default)]
    pub mode: PromptInjectMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prd_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrdIndex {
    #[serde(default = "default_next_id")]
    pub next_id: u64,
    #[serde(default)]
    pub prds: Vec<PrdMeta>,
    /// Per-target (`<agent_id>` or `"chat"`) persisted composer prompt mode & PRD target.
    #[serde(default)]
    pub composer_prefs: BTreeMap<String, ComposerPrdPref>,
}
```

- `PrdIndex::load(layout)` returns `PrdIndex::default()` (`next_id: 1`) when `index.json` does not exist; uses `fsutil::read_json` when present.
- `PrdIndex::save(layout)` ensures `layout.prds_dir()` exists and writes via `fsutil::atomic_write_json(&layout.prd_index(), self)`.
- **Security / path-safety invariant:** Engine commands only accept a PRD `id` validated via `normalize_prd_id` (strict `PRD-<digits>`) and resolved inside `layout.prds_dir()`. Arbitrary file paths are never accepted.

### 2.3 Structured Markdown Reuse (Zero Breakage to `workflow.rs`)

`am-core/src/workflow.rs` already provides M24a + M24-HF2 validated, byte-exact structured Markdown parsing and rendering:
- `pub type PrdDoc = crate::workflow::WorkflowDoc;`
- Re-export directly from `am-core/src/prd.rs`:
  - Types: `LineEnding`, `ListStyle`, `SectionBody`, `Section`, `DiffKind`, `DiffLine`, `DiffHunk`
  - Functions: `parse`, `render`, `list_to_description`, `can_convert_to_list`, `diff_hunks`, `has_placeholder`, `section_subtree_range`, `parent_section_index`, `move_section_up`, `move_section_down`, `remove_section_subtree`, `add_subsection`.
- **Zero edits to `am-core/src/workflow.rs`**, zero duplicated parser code, and guaranteed byte-exact round-trip (`render(&parse(s)) == s`) including CRLF/LF/BOM, `###` sub-sections (Description children indented under parent `##`), `####`+ / tables / code fences / nested lists (`kept_verbatim: true`), and rename-only heading splices.

**Metadata Header Sync Helper (`sync_metadata_header`):**
- When creating a new PRD, section 0 is `level = 1`, `title = format!("{id}: {title}")` (or `title`), with a clean metadata summary in its body:
  ```markdown
  # PRD-1: <Title>

  - **PRD ID:** PRD-1
  - **Status:** Draft
  - **Owner:** <owner>
  - **Target Milestone:** <target>
  ```
- On subsequent edits of an existing PRD, `sync_metadata_header(&mut doc, &meta, metadata_changed)` updates section 0 **only** if the user actually changed metadata fields (`title`, `status`, `owner`, `target_milestone`); if the user edited only section 4 (or edited nothing), untouched sections remain **byte-for-byte identical**.

### 2.4 Industry Best-Practice PRD Section Catalog & Creation Modes

`am-core/src/prd.rs` defines `pub struct PrdCatalogEntry` and `pub fn prd_catalog() -> &'static [PrdCatalogEntry]` with 12 recommended sections (each with `key`, `title`, `summary` one-liner for the picker, default `SectionBody`, and optional `subsections: &[(&str, &str)]`):

| # | Key | Heading (`##`) | Default Mode | Starter Guidance / Placeholder |
|---|---|---|---|---|
| 1 | `executive_summary` | Executive Summary / Overview | Description | `<2–3 sentences summarizing what we are building, why now, and the expected outcome.>` |
| 2 | `background` | Background & Context | Description | `<Current state, prior work, user feedback, or technical/business context motivating this PRD.>` |
| 3 | `problem_statement` | Problem Statement | Description | `<Who is affected, what fails or hurts today, and the cost of not solving it.>` |
| 4 | `goals_metrics` | Goals & Success Criteria | List (`Dash`) | `Goal: <primary outcome to achieve>` / `Metric / KPI: <measurable target and baseline>` / `Guardrail / Non-goal: <what must not regress>` |
| 5 | `personas` | Target Audience / Personas | List (`Dash`) | `<Primary persona>: <role, core workflow, and main need>` / `<Secondary persona>: <role and touchpoint>` |
| 6 | `scope` | Scope | Description + 2 `###` sub-sections | Parent intro `<Brief summary of delivery boundaries.>` + `### In Scope (MVP)` (`- <Must-have capability for initial release>`) + `### Out of Scope / Future Phases` (`- <Explicitly deferred item and why>`) |
| 7 | `requirements` | User Stories & Functional Requirements | Description | `As a <persona>, I want <capability> so that <benefit>.\n- Priority: P1 (Must-have)\n- Acceptance criteria: <verifiable pass/fail condition>` |
| 8 | `ux_design` | UX & Design Considerations | List (`Dash`) | `Entry points & core user flows: <...>` / `Empty, loading, and error states: <...>` / `Responsiveness, accessibility & theme notes: <...>` |
| 9 | `technical_nfr` | Technical Constraints & Non-Functional Requirements | List (`Dash`) | `Performance & latency: <...>` / `Security, privacy & permissions: <...>` / `Compatibility, storage & migration: <...>` / `Architecture constraints: <...>` |
| 10 | `risks_dependencies` | Dependencies, Risks & Assumptions | List (`Dash`) | `Dependency: <upstream milestone, service, or team>` / `Risk & mitigation: <failure mode and mitigation plan>` / `Assumption: <condition assumed to hold>` |
| 11 | `milestones` | Milestones / Phasing & Delivery Plan | List (`Numbered`) | `Phase 1 (MVP): <core deliverable>` / `Phase 2 (Follow-up): <enhancements>` / `Verification & rollout: <testing, review, release>` |
| 12 | `open_questions` | Open Questions | List (`Dash`) | `<Decision needed> — Owner: <name> · Target: <date>` |

**Creation functions in `am-core/src/prd.rs`:**
- `pub fn template_prd(meta: &PrdMeta, eol: LineEnding) -> PrdDoc`: `# <ID>: <Title>` + metadata block + all 12 catalog sections (including `### In Scope (MVP)` and `### Out of Scope / Future Phases` under `## Scope`).
- `pub fn blank_prd(meta: &PrdMeta, eol: LineEnding) -> PrdDoc`: `# <ID>: <Title>` + metadata block only; user picks sections from `prd_catalog()` and/or adds custom sections (any title, List or Description, plus optional `###` sub-sections).
- `pub fn add_catalog_section(doc: &mut PrdDoc, key: &str, next_sec_num: &mut usize) -> Option<usize>`: appends the chosen catalog section (and its default `###` sub-sections if any) with `dirty = true`.
- `pub fn add_custom_section(doc: &mut PrdDoc, title: &str, as_list: bool, next_sec_num: &mut usize) -> usize`: appends a new `level = 2` custom section (`List { Dash, vec![String::new()] }` or `Description`).

### 2.5 PRD Development Mode Prompt Wrapper (`am-core/src/prd.rs`)

Pure formatter called by the engine at delivery time:

```rust
pub fn format_prd_prompt(
    meta: &PrdMeta,
    prd_abs_path: &Path,
    user_text: &str,
) -> String
```

**Exact injected format (PRD Development Mode only):**
```text
[PRD-1 Development Mode] Title: User Authentication & SSO | Status: active
PRD file: D:\Koding\MyApp\.agentmonitor\prds\PRD-1.md
Directive: Read the PRD file above first. Plan, implement, and verify your work strictly against this PRD. When creating or updating cards in tasks.json, set "prd": "PRD-1" on every card belonging to this PRD, and reference PRD-1 in board.md milestones.

User request:
<user_text>
```
- **When `user_text.trim().is_empty()`** (e.g., user sent attachments only in PRD mode): omits the `User request:` block and leaves `attachment::prompt_block` to append right below the `Directive:` line.
- **When in Normal mode (`prd_id: None`):** `format_prd_prompt` is **never called**; delivered prompt is byte-identical to today.
- **Submit-proof compatibility (`am-engine/src/queue.rs`):** Line 1 starts with `[{id} Development Mode]` (distinct per PRD, short enough not to wrap at 80 cols). `submit_proof::snippet_count` already baselines `snippet_before` and `history_before` before paste, so repeated turns targeting the same PRD confirm cleanly.

### 2.6 `board.md` Milestone Matcher (`am-core/src/prd.rs`)

- `pub fn find_plan_milestones(plan_md: &str, prd_id: &str) -> Vec<String>`:
  - Scans `plan_md` lines outside fenced code blocks tracking the current `## ` heading.
  - Matches `prd_id` (case-insensitive whole-token boundary: not preceded/followed by ASCII alphanumeric or `-`, so `PRD-1` never false-matches `PRD-10` or `PRD-12`!) either in the `## ` heading itself or within that section's body.
  - Returns deduplicated `## ` heading titles in document order so `screens/plan.rs` can show `"Linked in plan: M26 | User Auth"` for each PRD.

### 2.7 Extensions to Existing `am-core` Modules

1. **`am-core/src/board.rs`:**
   - Add to `Card`:
     ```rust
     /// Optional parent PRD key (e.g. `"PRD-1"`), M25.
     #[serde(default, skip_serializing_if = "Option::is_none")]
     pub prd: Option<String>,
     ```
   - Add `#[serde(default)] pub prd: Option<String>` to `NewCard` and `#[serde(default)] pub prd: Option<Option<String>>` to `CardPatch`.
   - In `Board::create`: normalize `new.prd` via `am_core::prd::normalize_prd_id`.
   - In `Board::edit`: if `let Some(prd) = patch.prd`, set `c.prd = prd.and_then(|s| am_core::prd::normalize_prd_id(&s))`.
   - In `Board::normalize`: trim/uppercase valid `prd-N` strings (e.g. `"prd-2"` → `"PRD-2"`, whitespace-only → `None`), marking `out.prd_normalized` only when modified. Never drop an unknown non-empty PRD ID written by an agent unless it is whitespace-only.
   - Unit tests: pre-M25 `tasks.json` without `"prd"` loads cleanly with `prd: None` and omits `"prd"` on serialize; `CardPatch` sets, changes, and clears `prd`; case normalization (`"prd-3"` → `"PRD-3"`).
2. **`am-core/src/queue.rs`:**
   - Add to `QueueItem`:
     ```rust
     /// Optional PRD target for PRD Development Mode prompt injection (M25).
     #[serde(default, skip_serializing_if = "Option::is_none")]
     pub prd_id: Option<String>,
     ```
   - Backward-compatible with existing `queue.json` files (omitted when `None`).
3. **`am-core/src/chat.rs`:**
   - Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub prd_id: Option<String>` to `Post` so Chat posts sent in PRD Development Mode display a `PRD-N` badge and survive restart.
4. **`am-core/src/eventlog.rs`:**
   - Add `EventKind::Prd` (`"prd"`).
   - Map `EventKind::Prd => Tap::NotShown` in `am-engine/src/activity.rs::tap_rule` (exhaustive match).
5. **`am-core/src/errcode.rs`:**
   - Add to `CODES` (every code MUST be raised in `am-engine/src/prd.rs` to satisfy `am-engine/src/error_codes_tests.rs`):
     - `("prd.index_read", E, "the PRD index could not be read")`
     - `("prd.index_save", E, "the PRD index could not be saved")`
     - `("prd.open", E, "the PRD file could not be opened")`
     - `("prd.save", E, "the PRD file could not be saved")`
     - `("prd.delete", E, "the PRD could not be deleted")`

---

## 3. Engine Behaviour (`am-engine`)

### 3.1 Own Module and State (`am-engine/src/prd.rs`)

Per `architecture.md` §6, `Floor` holds `pub(crate) prds: crate::prd::PrdState` — **zero** PRD fields on `Runtime` and **zero** code added to `Floor::update_runtime`.

```rust
pub(crate) struct PrdState {
    pub index: PrdIndex,
    pub last_scan: Option<Instant>,
    pub last_summary: Option<PrdSummaryList>,
}
```
Add `pub prd_scan_every: Duration` (default `Duration::from_secs(5)`) to `EngineConfig` (`am-engine/src/api.rs`).

### 3.2 Lifecycle & Commands (`am-engine/src/prd.rs`)

1. **Open & Periodic Scan (`scan_prds`):**
   - Called once at `Floor::open` (before initial `emit_view(true)`), after every PRD mutation, on `EngineCommand::PrdList` / `Refresh`, and periodically in `Floor::tick` every `cfg.prd_scan_every`.
   - Reads `index.json` (if missing, empty `PrdIndex`; if unreadable/corrupt, raises `prd.index_read` once without overwriting disk).
   - Checks existence of each `PRD-<N>.md` (flagging `file_missing: bool` on `PrdSummary` if externally deleted so UI warns cleanly without crashing).
   - Emits `EngineEvent::Prd(PrdEvent::List(summary_list))` and marks `FloorView` dirty whenever the summary list changes.
2. **Create (`prd_create`):**
   - Validates non-empty `title`, trims `owner` and `target_milestone`, allocates `id = format!("PRD-{}", index.next_id)`, increments `next_id`, constructs `PrdMeta` (`file = format!("{id}.md")`, `status = Draft` or requested status).
   - Builds `PrdDoc` via `template_prd` (From template) or `blank_prd` (Blank), renders via `am_core::prd::render(&doc)`.
   - Atomically writes `PRD-<N>.md` (`fsutil::atomic_write`) then atomically writes `index.json` (`PrdIndex::save`). On failure, faults `prd.save` / `prd.index_save` and rolls back cleanly.
   - Logs `EventKind::Prd` `{ "action": "create", "id": id, "mode": "template"|"blank" }`.
   - Emits `PrdEvent::List(...)` + `PrdEvent::Opened(PrdOpenResult::Loaded(...))` so the UI lands directly in the editor for the newly created PRD!
3. **Open (`prd_open`):**
   - Validates `id` via `normalize_prd_id`, looks up `PrdMeta` in `index`.
   - Checks `metadata.len() <= MAX_PRD_BYTES`, reads bytes, validates UTF-8, computes SHA-256 hex (`sha2::Sha256`), reads `mtime` ISO string, parses `PrdDoc = am_core::prd::parse(&text)`.
   - On error (`>1 MiB`, invalid UTF-8, missing file, I/O error): raises `prd.open` fault and emits `PrdEvent::Opened(PrdOpenResult::Refused { id, path, reason })`.
   - On success: emits `PrdEvent::Opened(PrdOpenResult::Loaded(Box::new(PrdLoaded { meta, path, hash, modified_iso, raw_text, doc })))`.
4. **Save (`prd_save`):**
   - Validates `id` and `PrdMeta` existence.
   - **SHA-256 Disk-Conflict Guard (before writing a single byte):**
     - If `expect_hash` is `Some(expected)` and disk file is missing or its SHA-256 != `expected` → emit `PrdEvent::SaveConflict(PrdConflict { id, path, disk_hash, disk_modified, disk_text })` and return without writing.
   - Syncs `meta` (`title`, `status`, `owner`, `target_milestone`, `updated_at = now_iso()`), updates section 0 header only if metadata changed, renders `rendered = am_core::prd::render(&doc)`, verifies `rendered.len() as u64 <= MAX_PRD_BYTES`.
   - Atomically writes `PRD-<N>.md`, then updates & atomically saves `index.json`. On write error → fault `prd.save` / `prd.index_save` + `PrdEvent::SaveFailed`.
   - If `status` transitioned to `Archived` or `Done`, keeps any `composer_prefs` pointing to it so the UI can show an explicit `"PRD-N is archived/done — switch PRD or Normal"` banner rather than silently changing mode behind the user's back (see §3.3).
   - Logs `EventKind::Prd` `{ "action": "save", "id": id, "status": ... }` and emits `PrdEvent::Saved` + `PrdEvent::List`.
5. **Quick Status / Rename / Archive (`prd_update_meta`):**
   - Allows changing `status` (`Draft` / `Active` / `Done` / `Archived`), `title`, `owner`, or `target_milestone` directly from the PRD list, Board, or Plan without opening the full document.
   - Updates `index.json` atomically; if `PRD-<N>.md` exists and is within cap & valid UTF-8, updates only the `# ` heading / metadata block via byte-exact parse+render (only touching section 0). Logs `EventKind::Prd`.
6. **Delete (`prd_delete`):**
   - Validates `id`, removes `PRD-<N>.md` (ignoring `NotFound`, faulting `prd.delete` on real I/O error), removes entry from `index.prds`, resets any `index.composer_prefs` entry referencing `id` back to `PromptInjectMode::Normal` (`prd_id: None`), saves `index.json`.
   - Per **OQ4** (recommended default): calls `with_board(&self.layout, ...)` to clear `card.prd = None` on any card in `tasks.json` whose `prd` matched `id`, then triggers `scan_tasks()` so Board & Plan update immediately.
   - Logs `EventKind::Prd` `{ "action": "delete", "id": id, "unlinkedCards": count }`.
   - Emits `PrdEvent::Deleted { id }` + `PrdEvent::List`.
7. **Composer Mode Preference (`prd_set_composer_pref`):**
   - Updates `index.composer_prefs.insert(target, ComposerPrdPref { mode, prd_id })` (where `target` is an agent id or `"chat"`), saves `index.json` atomically, emits `PrdEvent::List`.
   - Also cleans up stale `composer_prefs` entries when an archived agent is permanently removed (`Floor::remove_agent`).

### 3.3 Prompt Injection Pipeline (`composer.rs`, `queue.rs`, `chat.rs`, `cancel.rs`)

**Why Engine-side delivery formatting (same pattern as `attachment::prompt_block`)?**
1. **`EngineCommand::QueueAdd` (`am-engine/src/api.rs`):**
   - Add `#[serde(default)] pub prd_id: Option<String>`.
   - In `Floor::composer_send`:
     - If `prd_id` is `Some(raw)`: validate via `normalize_prd_id`, verify the PRD exists in `self.prds.index`, its `status.is_targetable()` (`Draft` or `Active`), and `PRD-<N>.md` exists on disk. If not, refuse cleanly via `self.composer_refuse(agent, reason, steer)` before queuing or copying attachments!
     - Store `item.prd_id = validated_prd_id` on `QueueItem`.
     - `record_prompt_history(agent, &text)` continues recording the **clean user prompt text** (`item.text`) — zero boilerplate in `prompt-history.json`.
     - Log `"prd": item.prd_id` in `EventKind::QueueAdd`.
2. **Delivery formatting (`am-engine/src/queue.rs::try_deliver`):**
   - When `item.kind == QueueKind::Prompt`:
     - Start with `let raw_user = item.text.clone().unwrap_or_default();`.
     - If `let Some(prd_id) = &item.prd_id`:
       - Look up `meta` in `self.prds.index` and `abs_path = self.layout.prd_file(prd_id)`.
       - If found, wrap with `am_core::prd::format_prd_prompt(meta, &abs_path, &raw_user)`.
       - If the PRD was deleted while waiting in the queue, mark the item failed with `"target PRD {prd_id} was deleted"` (respecting `queue_continue_on_failure`) rather than silently dropping the PRD directive.
     - Append `am_core::attachment::prompt_block(&item.attachments)` cleanly below.
   - **Send vs Steer:** Both `Delivery::Idle` (Send) and `Delivery::Now` (Steer) pass through `try_deliver` identically, so PRD Development Mode works seamlessly for both!
   - **Queue Edit (`QueueEdit`):** Edits `item.text` and `item.attachments` while preserving `item.prd_id` intact.
   - **Queue Preview (`QueueItemView`):** Keeps clean user text in `preview` while exposing `item.prd_id` so the Queue tab displays a crisp `PRD-1` badge.
   - **Cancel / Resend / SteerFailed (`cancel.rs`, `queue.rs`):** `TurnCancelled`, `PromptRestored`, and `SteerFailed` return `item.text` (clean user text, never double-wrapped!).
3. **Chat composer (`EngineCommand::ChatPost` & `am-engine/src/chat.rs`, OQ2):**
   - Add `#[serde(default)] pub prd_id: Option<String>` to `EngineCommand::ChatPost`.
   - For top-level posts (ignored/refused on card-question replies), validate `prd_id` against `self.prds.index` (`is_targetable()` + file exists).
   - Store `post.prd_id = validated_prd_id` on `Post` (so Chat displays a `PRD-1` badge on the post, while keeping post body readable).
   - When routing the inbox `MessageDraft` to recipient agent(s), wrap the outgoing message body with `am_core::prd::format_prd_prompt(meta, &abs_path, &post.text)` so the orchestrator/agents receive the exact same structured PRD context whether prompted from Chat or from a terminal composer!
   - Record clean `text` in `"chat"` prompt history.

### 3.4 `PROTOCOL.md` Updates (`am-engine/src/protocol.rs`)

Update `protocol_md_with` to add:
1. Under `## The work: board.md and tasks.json`:
   - Include optional `"prd": "PRD-1"` in the card JSON schema example:
     `{ "title": "...", "status": "todo | doing | blocked | done", "assignee": "<agent id>", "priority": 1, "deps": ["AMN-3"], "prd": "PRD-1" }`
   - Explain: `"Set \"prd\": \"PRD-N\" on every card that belongs to a PRD so the Board and Plan track epic progress."`
2. Add a concise `## PRDs (.agentmonitor/prds/)` section:
   - Names `.agentmonitor/prds/index.json` (metadata index) and `.agentmonitor/prds/PRD-<N>.md` (Markdown specs).
   - Clarifies PRDs are user-authored (read-only for agents; propose changes via Chat or a card `humanQA`).
   - Documents the `board.md` convention: reference `PRD-N` in the milestone heading or header (e.g. `## M26 | Feature Name (PRD-1)`) so the Plan screen links milestones to their parent PRD automatically.

### 3.5 Exact API Shapes (`am-engine/src/api/prd.rs` + `am-engine/src/api.rs`)

Create `app/crates/am-engine/src/api/prd.rs` and `pub use prd::*;` in `am-engine/src/api.rs`:

**`EngineCommand` additions:**
```rust
/// M25: PRD Creator/Editor and per-agent composer PRD preferences.
PrdList,
PrdCreate {
    title: String,
    owner: String,
    target_milestone: String,
    from_template: bool,
},
PrdOpen {
    id: String,
},
PrdSave(Box<PrdSaveRequest>),
PrdUpdateMeta {
    id: String,
    title: Option<String>,
    status: Option<am_core::prd::PrdStatus>,
    owner: Option<String>,
    target_milestone: Option<String>,
},
PrdDelete {
    id: String,
},
PrdSetComposerPref {
    target: String, // agent id or "chat"
    mode: am_core::prd::PromptInjectMode,
    prd_id: Option<String>,
},
```
Plus backward-compatible `#[serde(default)] pub prd_id: Option<String>` on `EngineCommand::QueueAdd` and `EngineCommand::ChatPost`, and `#[serde(default)] pub prd: Option<String>` on `EngineCommand::BoardCreate`.

**`EngineEvent` addition:**
```rust
/// M25: PRD list, open, save, conflict, delete, or error events.
Prd(PrdEvent),
```

**`FloorView` addition (`am-engine/src/api.rs`):**
```rust
/// M25: compact PRD summaries + persisted composer PRD preferences (no Markdown bodies).
#[serde(default)]
pub prds: PrdSummaryList,
```

**Types in `am-engine/src/api/prd.rs`:**
- `PrdSummary`: `id`, `title`, `file`, `path: PathBuf`, `status: PrdStatus`, `owner`, `target_milestone`, `created_at`, `updated_at`, `file_missing: bool`.
- `PrdSummaryList`: `items: Vec<PrdSummary>`, `composer_prefs: BTreeMap<String, ComposerPrdPref>`.
- `PrdSaveRequest`: `id`, `title`, `status`, `owner`, `target_milestone`, `doc: PrdDoc`, `expect_hash: Option<String>`, `metadata_changed: bool`.
- `PrdLoaded`: `meta: PrdMeta`, `path: PathBuf`, `hash: String`, `modified_iso: Option<String>`, `raw_text: String`, `doc: PrdDoc`.
- `PrdOpenResult`: `Loaded(Box<PrdLoaded>)` | `Refused { id: String, path: PathBuf, reason: String }`.
- `PrdSaveResult`: `meta: PrdMeta`, `path: PathBuf`, `hash: String`.
- `PrdConflict`: `id: String`, `path: PathBuf`, `disk_hash: Option<String>`, `disk_modified: Option<String>`, `disk_text: Option<String>`.
- `PrdEvent`: `List(PrdSummaryList)` | `Opened(PrdOpenResult)` | `Saved(PrdSaveResult)` | `SaveConflict(PrdConflict)` | `SaveFailed { id: String, reason: String }` | `Deleted { id: String, unlinked_cards: usize }`.

---

## 4. Desktop UI (`am-app`)

### 4.1 Architecture Boundary (Zero `am_core`/`am_engine` in `screens/*`)

Per `architecture.md` §1 & §8 and M24a.2f:
- `am-app` performs **zero** PRD disk reads or writes. All mutations go through `EngineCommand::Prd*` / `BoardEdit` / `BoardCreate`.
- `screens/prd.rs`, `screens/composer.rs`, `screens/board.rs`, `screens/plan.rs`, `screens/floor_win.rs`, `screens/popout.rs`, and `screens/chat.rs` import **zero** `am_core` or `am_engine` types.
- `am-app/src/prd.rs` owns UI state (`PrdUi`, `PrdMsg`, `PrdSummary`, `PrdSummaryList`, `PrdStatus`, `PromptInjectMode`, `PrdStage`) and wraps **pure** `am_core::prd` helpers (`render`, `diff_hunks`, `prd_catalog`, `can_convert_to_list`, `list_to_description`, `find_plan_milestones`, `has_placeholder`, subtree move/add/remove) with zero I/O — matching `am-app/src/workflow.rs`.
- `am-app/src/prd_map.rs` converts `am_engine::PrdEvent` / `PrdSummaryList` ↔ UI types.
- **M24-HF1 Guard on "Open in external editor":** `open_prd_external(path)` is guarded under `cfg!(test) || std::env::var_os("AM_DEMO").is_some()` (mirroring `screens::about::open_folder_with` and `TabShowInExplorer`) so automated tests and demo mode never spawn File Explorer / Notepad / VS Code or steal OS focus.

### 4.2 Sidebar & PRD Creator/Editor Screen (`Screen::Prds`, `screens/prd.rs`)

- Add `Screen::Prds` (`app/state.rs`) and sidebar item `◫ PRDs` under **Floor** (right below `¶ Plan` and above `Workflow`, showing active/total PRD count when `> 0`, OQ5).
- Per-floor UI state `pub prd_ui: HashMap<FloorId, crate::prd::PrdUi>` on `App` (preserves unsaved edits across tab switches, same pattern as `workflow_ui`).
- **List view (when no PRD is open in the editor):**
  - Header: `"PRDs"`, status filter (`All` | `Draft` | `Active` | `Done` | `Archived`), search input, **`+ New PRD`** (`Btn::Primary`).
  - Empty state: centered choice cards **Create from template** and **Start blank** explaining how PRDs drive PRD Development Mode and Board/Plan epics.
  - PRD rows/cards: `PRD-N` mono key, title, inline status badge (`Draft`/`Active`/`Done`/`Archived`), owner & target milestone, live linked card progress (`3/8 done` computed from `floor.board.cards`), updated clock, and actions (**Edit**, **Status menu**, **View cards**, **Archive / Restore**, **Delete**).
- **Create modal (`Modal::PrdCreate`):**
  - Mode selector: **From template** (12 recommended industry sections pre-filled) vs **Blank** (empty doc, pick from catalog or custom sections).
  - Fields: Title (required), Owner (optional), Target Milestone (optional, e.g. `M26`).
  - Submit dispatches `EngineCommand::PrdCreate`, which writes the file and opens it straight into the structured editor.
- **Structured Editor view (reusing M24a/M24-HF2 layout conventions):**
  - **Top bar:** `← All PRDs` back button (prompts if dirty), `PRD-N` badge, **Edit | Preview** segmented toggle, **Open in editor** (M24-HF1 guarded), **Reload**, **Save** (`Btn::Primary`, enabled when dirty and not in conflict).
  - **Metadata bar:** editable Title input, Status picker (`Draft` | `Active` | `Done` | `Archived`), Owner input, Target Milestone input, and live linked-card chip (`3/8 cards done · View on Board`).
  - **Split Edit pane:**
    - **Left rail (section tree):** `#` Header/Intro + `##` sections + indented `###` sub-sections (up/down subtree reorder, remove, dirty dot `●`, `+ Sub` on `##` sections), plus two bottom add actions:
      - **`+ Recommended section`** → opens inline catalog popover listing all 12 best-practice sections with one-line descriptions and `✓ Added` indicator for sections already in the doc.
      - **`+ Custom section`** → opens inline mini-form (Title input + **List** / **Description** radio + Add).
    - **Right pane (selected section):** Title input (`##` or `###`), **List | Description** toggle (always Description for `###`; List disabled with tooltip `"Text has more than list items"` for non-flat text), Bullets/Numbered toggle in List mode, mono `text_editor` in Description mode, `"Kept as written"` chip, and `<...>` placeholder count notice.
  - **Preview view:** renders `doc_render(&doc)` via `screens/md.rs`.
  - **Conflict banner (`SaveConflict`):** `"PRD-N.md changed on disk at <time>. Saving is paused."` + **Reload (lose edits)** + **Compare** (line diff hunks).
  - **Delete confirmation modal (`Modal::PrdDelete { id, title, linked_cards }`):** shows exact count of linked cards (`"3 cards on the Board are linked to PRD-1. Deleting removes PRD-1.md and clears their PRD link. Archive instead to keep card history."`) with **Archive instead**, **Cancel**, and **Delete PRD** (`Btn::Danger`).

### 4.3 Composer PRD Development Mode (`screens/composer.rs`, `screens/chat.rs`, `screens/floor_win.rs`, `screens/popout.rs`)

- **Context strip at top of composer box** (wrapping row above `text_editor`, keeping M21.1 / M23.4 bottom toolbar thresholds untouched!):
  - Segmented toggle: **`Normal`** | **`PRD dev`**.
  - When **`PRD dev`** is active:
    - Reads targetable PRDs (`Draft` | `Active`) strictly from `ctx.prds` (passed via `ComposerCtx` from `floor_snapshot_by_id(ctx.floor)` — **never** `app.floor`, preserving M24b multi-window isolation!).
    - If targetable PRDs exist: shows `pick_list` (`PRD-1 · <Title> [Active]`) + **`Open ↗`** quick button + compact `"PRD context injected"` caption.
    - If selected PRD was archived or marked Done: shows warning pill `"PRD-1 (archived)"` + picker to switch or **`Normal`** toggle; Send/Steer disabled with clear tooltip until resolved.
    - If zero targetable PRDs exist: shows `"No active or draft PRDs in this folder"` + **`+ Create PRD`** button; Send/Steer disabled with tooltip `"Create a PRD or switch to Normal"`.
  - Toggling mode or picking a PRD sends `EngineCommand::PrdSetComposerPref { target, mode, prd_id }` so selection persists across restarts and syncs across Floor, Detail, Pop-out, and Moved Floor Window for the same `(floor, agent)`.
  - `Draft::clear_after_send()` resets `SendMode::Steer` → `SendMode::Send` as today, but **preserves** PRD Development Mode & selected `prd_id` across turns!
  - **Moved Floor Window & Pop-out (`screens/floor_win.rs`, `screens/popout.rs`):** Clicking **`Open ↗`** or **`+ Create PRD`** routes through `OpenInMainTarget::Prd(Option<String>)` (bringing main window to that floor's tab and opening `Screen::Prds` — never trying to open the PRD editor inside a reduced window or pop-out).
  - **Chat screen (`screens/chat.rs`, OQ2):** Same compact `Normal | PRD dev` strip in the top-level Chat composer (hidden when replying to a card question). Sent Chat posts with `prd_id` show a `PRD-N` badge pill (clickable to open that PRD).
  - **Queue tab (`screens/queue.rs`):** Queued/delivered items with `prd_id: Some(id)` show a compact `PRD-N` badge alongside the clean user prompt preview.

### 4.4 Board & Plan PRD Linkage (`screens/board.rs`, `screens/plan.rs`)

**Task Board (`screens/board.rs`):**
- **No PRDs in folder:** Exact existing Board layout + subtle **`◫ PRDs`** header button next to `¶ Plan`.
- **One or more PRDs in folder:**
  1. **PRD Parent Summary Strip** (horizontal scrollable row of compact parent epic cards above columns, collapsible via header toggle):
     - `"All PRDs"` reset pill + one card per non-archived PRD (`PRD-N`, status badge, title, progress bar + `done/total` count e.g. `3/8 done`, blocked indicator if any, click to filter, `↗` button to open PRD) + `"Unlinked (k)"` pill when unlinked cards exist + `"Show archived (m)"` toggle if archived PRDs exist.
  2. **Header controls:** `PRD` filter dropdown (`All PRDs`, each PRD, `Unlinked`) + **`Columns` | `By PRD`** segmented view switch.
  3. **`By PRD` view:** Collapsible parent epic groups (one per PRD matching filter, plus `Unlinked`), each showing PRD key, title, status, progress bar (`3/8 done`), quick `Open PRD` and `+ Add card` (pre-linked to that PRD!), and its cards grouped by status underneath.
  4. **Card chips & editing:**
     - `card_view`: renders compact `PRD-N` badge when `c.prd.is_some()` (muted `PRD-N (missing)` if not in index).
     - `detail`: adds **`PRD`** `pick_list` (`None`, `PRD-1 · <Title>`, ...) + `↗` Open button; selection sends `EngineCommand::BoardEdit` with `patch.prd = Some(...)`.
     - `new_card_dialog`: adds optional **`PRD`** `pick_list`, defaulting to the currently selected Board PRD filter when active.

**Plan (`screens/plan.rs`):**
- **No PRDs in folder:** Existing Plan layout + subtle **`◫ PRDs`** button in header and quiet `"No PRDs yet · Create PRD"` prompt in the right rail.
- **One or more PRDs in folder:**
  - Widen the right rail from `280px` to `320px` and add a **`PRDS`** section above **`REFUSED EDITS`** (with `+ New PRD` button).
  - Each PRD card displays: `PRD-N` + status tag + title, progress bar (`3/8 done · 2 doing · 1 blocked`), matched `board.md` milestone headings from `find_plan_milestones(&plan.text, &prd.id)` (or `"Not referenced in board.md yet"`), and quick actions: **`Open / Edit`** (`Screen::Prds`), **`Cards`** (`Screen::Board` filtered to `PRD-N`), and **`Develop with lead`** (switches to Floor/lead with composer set to `PRD dev` targeting `PRD-N`!).

### 4.5 FakeBackend Parity (`am-app/src/fake_prd.rs`)

Add `am-app/src/fake_prd.rs` handling all `Prd*` commands, `QueueAdd.prd_id`, `ChatPost.prd_id`, `BoardCreate.prd`, and `CardPatch.prd` in memory — seeded with 2 realistic demo PRDs (`PRD-1` Active linked to sample cards + `board.md` milestone, `PRD-2` Draft) plus conflict/refused simulation helpers for `AM_DEMO=1` and automated UI tests.

---

## 5. Designer Mockup Specification (`app/design/`)

Designer (`m25-design`) can begin immediately using this specification. Use the existing dark/light design tokens and interactive state switcher conventions from `app/design/styles-m24.css`.

| File | Purpose & Required Interactive States |
|---|---|
| **`app/design/styles-m25.css`** | Shared M25 styles (dark & light CSS variables matching `styles-m24.css`, PRD status pills `Draft`/`Active`/`Done`/`Archived`, progress bars, composer context strip, epic parent cards). |
| **`app/design/prd-editor-m25.html`** | **Screen: `Screen::Prds` (List, Creator, Structured Editor, Preview, Modals)**<br>1. **Empty state:** No PRDs in folder → Create from template / Start blank cards.<br>2. **PRD List + Sidebar:** Sidebar `◫ PRDs` with badge; list of 4 PRDs (`PRD-1` Active `3/8 done`, `PRD-2` Draft, `PRD-3` Done `5/5 done`, `PRD-4` Archived) with status filter, search, `+ New PRD`.<br>3. **Create modal:** From template vs Blank choice + Title, Owner, Target Milestone inputs.<br>4. **Structured Editor (Edit + Preview):** Top bar (`← All PRDs`, `PRD-1`, `Edit \| Preview`, `Open in editor`, `Reload`, `Save`), Metadata strip, left section tree (`#` + `##` + indented `### In Scope (MVP)` / `### Out of Scope`, dirty dot, reorder/remove, `+ Sub`, `+ Recommended section` 12-item catalog popover with checkmarks, `+ Custom section` mini-form), right editor (List Bullets/Numbered vs Description, disabled List tooltip, `"Kept as written"` chip, `<...>` placeholder highlight), and Markdown Preview tab.<br>5. **Conflict & Delete states:** Disk-conflict banner with `Reload` + `Compare` line diff; Delete modal showing linked card count + `Archive instead` option. |
| **`app/design/composer-prd-mode-m25.html`** | **Composer Prompt Injection Mode across Surfaces & Widths**<br>1. **Normal mode:** Compact `Normal \| PRD dev` strip at top of composer, existing bottom toolbar unchanged.<br>2. **PRD dev active:** `PRD-1 · User Auth [Active]` picker + `Open ↗` button + accent cue + Send / Steer toggle + collapsible tooltip previewing injected context block.<br>3. **Empty state:** `PRD dev` selected when folder has 0 targetable PRDs → inline `"No active or draft PRDs"` + `+ Create PRD` button, Send disabled.<br>4. **Archived/Done warning state:** Previously selected `PRD-3` archived → warning badge + switch/Normal CTA.<br>5. **Narrow width (460 px):** Moved Floor Window & Pop-out proving clean wrapping with M23.4 toolbar and zero clipping.<br>6. **Chat & Queue:** Chat composer with `Normal \| PRD dev`, sent Chat post with `PRD-1` pill, and Queue tab item with `PRD-1` badge + clean user prompt preview. |
| **`app/design/board-plan-prd-m25.html`** | **Board & Plan PRD Linkage**<br>1. **Board — No PRDs:** Clean Kanban with only subtle `◫ PRDs` header button.<br>2. **Board — Columns view with PRDs:** Top PRD parent summary strip (`All PRDs`, `PRD-1` Active `3/8 done` bar, `PRD-2` Draft `1/4 done`, `Unlinked (3)`), active filter highlight, cards with `PRD-1` badges, Card Detail pane with `PRD` dropdown + `Open ↗`, New Card modal with `PRD` picker.<br>3. **Board — By PRD view:** Collapsible epic groups (`PRD-1`, `PRD-2`, `Unlinked`) with progress bars, quick `Open PRD` / `+ Add card`, and grouped cards.<br>4. **Plan (`board.md`) with PRDs:** Rendered `board.md` left pane + `320px` right rail showing **PRDs** panel (`PRD-1` progress, matched milestone `M26 \| User Auth`, `Open / Edit`, `Cards`, `Develop with lead`) above **Refused edits**. |

---

## 6. Disjoint File Ownership and Parallel Schedule

Backend owns ONLY `am-core/**` and `am-engine/**`. Frontend owns ONLY `am-app/**`. Zero files overlap.

| Owner | Owned files (exact) |
|---|---|
| **Backend (`am-core`, `am-engine`)** | `app/crates/am-core/src/prd.rs` (new — schema, catalog, templates, `format_prd_prompt`, `find_plan_milestones`, re-exported `workflow` Markdown primitives)<br>`app/crates/am-core/src/lib.rs` (declare `pub mod prd`)<br>`app/crates/am-core/src/layout.rs` (`prds_dir`, `prd_index`, `prd_file`)<br>`app/crates/am-core/src/board.rs` (`Card.prd`, `NewCard.prd`, `CardPatch.prd`, normalization, unit tests)<br>`app/crates/am-core/src/queue.rs` (`QueueItem.prd_id`)<br>`app/crates/am-core/src/chat.rs` (`Post.prd_id`)<br>`app/crates/am-core/src/eventlog.rs` (`EventKind::Prd`)<br>`app/crates/am-core/src/errcode.rs` (`prd.*` error codes)<br>`app/crates/am-engine/src/prd.rs` (new — `PrdState`, scan, create, open, save + SHA-256 conflict, update_meta, delete + board unlink, composer prefs)<br>`app/crates/am-engine/src/api/prd.rs` (new — `PrdSummary`, `PrdSummaryList`, `PrdSaveRequest`, `PrdEvent`, etc.)<br>`app/crates/am-engine/src/api.rs` (`EngineCommand::Prd*`, `QueueAdd.prd_id`, `ChatPost.prd_id`, `BoardCreate.prd`, `EngineEvent::Prd`, `FloorView.prds`, `EngineConfig.prd_scan_every`)<br>`app/crates/am-engine/src/lib.rs` (declare `mod prd`)<br>`app/crates/am-engine/src/floor.rs` (minimal: hold `prds: PrdState`, call `scan_prds` / `tick_prds`, wire `handle` arms, clean `composer_prefs` in `remove_agent`, `FloorView.prds`)<br>`app/crates/am-engine/src/composer.rs` (`composer_send` validates & attaches `prd_id`)<br>`app/crates/am-engine/src/queue.rs` (`try_deliver` wraps prompt via `format_prd_prompt` when `prd_id` is `Some`)<br>`app/crates/am-engine/src/chat.rs` (`chat_post` validates `prd_id`, stores on `Post`, wraps routed message body)<br>`app/crates/am-engine/src/board.rs` (pass `prd` in `board_create` / `board_edit` logging)<br>`app/crates/am-engine/src/protocol.rs` (`PROTOCOL.md` card `"prd"` field + `## PRDs` section)<br>`app/crates/am-engine/src/activity.rs` (`EventKind::Prd => Tap::NotShown`)<br>`app/crates/am-engine/tests/prd_flow.rs` (new — end-to-end integration test suite) |
| **Frontend (`am-app`)** | `app/crates/am-app/src/prd.rs` (new — `PrdUi`, `PrdMsg`, pure `am_core::prd` wrappers, M24-HF1 guarded external open)<br>`app/crates/am-app/src/prd_map.rs` (new — engine ↔ UI mapping)<br>`app/crates/am-app/src/fake_prd.rs` (new — in-memory FakeBackend PRD + preference simulation)<br>`app/crates/am-app/src/screens/prd.rs` (new — List, Create modal, Editor, Catalog picker, Custom section, Preview, Conflict Compare, Delete modal; zero `am_core`/`am_engine` imports)<br>`app/crates/am-app/src/screens/mod.rs` (declare `pub mod prd`)<br>`app/crates/am-app/src/app/update/prd.rs` (new — `update_prd` + event handlers)<br>`app/crates/am-app/src/app/update/mod.rs`, `tick.rs`, `composer.rs`, `chat.rs`, `board.rs`, `moved_win.rs` (wire PRD events, composer PRD mode, Board/Plan linkage, `OpenInMainTarget::Prd`)<br>`app/crates/am-app/src/app/state.rs`, `app/view.rs`, `app.rs` (`Screen::Prds`, `Modal::PrdCreate`/`PrdDelete`, `Message::Prd`, `App.prd_ui`, sidebar `◫ PRDs`)<br>`app/crates/am-app/src/model.rs`, `model/board.rs`, `model/queue.rs`, `bridge.rs`, `cmd.rs`, `engine_backend.rs`, `fake.rs`, `fake/backend.rs`, `fake/seed.rs`<br>`app/crates/am-app/src/composer.rs`, `screens/composer.rs`, `screens/chat.rs`, `screens/queue.rs`, `screens/floor.rs`, `screens/floor_win.rs`, `screens/popout.rs`, `screens/board.rs`, `screens/plan.rs`<br>`app/crates/am-app/src/app/prd_tests.rs` (new — UI & multi-window isolation tests) |

**Parallel execution schedule (single uncommitted tree, separate `CARGO_TARGET_DIR`):**
1. **Review Gate:** User approves `app/docs/plan-m25.md` and the 3 Designer mockups in `app/design/`.
2. **Stage 1 (Backend foundation):** Backend lands `M25-B01` (`am-core`) and `M25-B02` (`am-engine/src/api/prd.rs` + `api.rs` shapes + minimal `am-app` compile compat if needed for existing `QueueAdd`/`ChatPost`/`BoardCreate` struct literals) and verifies `cargo check -p am-engine`. Backend signals lead; lead starts Frontend.
3. **Stage 2 (Parallel):**
   - Backend completes `M25-B03`..`M25-B05` (`CARGO_TARGET_DIR=app\target-m25-be`).
   - Frontend builds `M25-F01`..`M25-F05` (`CARGO_TARGET_DIR=app\target-m25-fe`; can run as one Frontend dev or split sequentially into `F01–F02` then `F03–F05`).
4. **Stage 3 (Verification & Release):** Tester (`M25-T01`..`M25-T03`) → Reviewer (`M25-R01`) → Documentation → Windows Vulkan Whisper installer (`app\scripts\package.ps1`).

---

## 7. Tasks per Owner

### Designer
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M25-D01** | DES | Create `app/design/styles-m25.css`, `prd-editor-m25.html`, `composer-prd-mode-m25.html`, and `board-plan-prd-m25.html` covering every state in §5 in dark and light themes. | Design review gate |

### Backend (`am-core`, `am-engine`)
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M25-B01** | BE | `am-core`: create `prd.rs` (schema, monotonic `PrdIndex`, `ComposerPrdPref`, 12-section catalog, `template_prd` / `blank_prd`, `sync_metadata_header`, `format_prd_prompt`, `find_plan_milestones`, re-exported `workflow` Markdown helpers); extend `layout.rs`, `board.rs` (`Card.prd`, `NewCard.prd`, `CardPatch.prd`), `queue.rs` (`QueueItem.prd_id`), `chat.rs` (`Post.prd_id`), `eventlog.rs` (`EventKind::Prd`), `errcode.rs` (`prd.*`). Unit tests for every format, backward-compatible serde, byte-exact round-trip, and milestone matching. | M25.1a–d, M25.2b, M25.3a |
| **M25-B02** | BE | API shapes (`am-engine/src/api/prd.rs`, `api.rs`, `activity.rs`): `EngineCommand::Prd*`, `QueueAdd.prd_id`, `ChatPost.prd_id`, `BoardCreate.prd`, `EngineEvent::Prd`, `FloorView.prds`, `EngineConfig.prd_scan_every`, `EventKind::Prd => Tap::NotShown`. Verify `cargo check -p am-engine` passes so Frontend can start. | All M25 |
| **M25-B03** | BE | Engine PRD store (`am-engine/src/prd.rs`, `floor.rs`): `PrdState`, `scan_prds` / `tick_prds`, `prd_create` (template/blank, atomic write), `prd_open` (1 MiB, UTF-8, SHA-256), `prd_save` (SHA-256 conflict check, atomic write), `prd_update_meta`, `prd_delete` (clears `composer_prefs` & linked `tasks.json` cards via `with_board`), `prd_set_composer_pref`, cleanup on `remove_agent`. | M25.1a–f, M25.2e, M25.3a |
| **M25-B04** | BE | Prompt injection & protocol (`composer.rs`, `queue.rs`, `chat.rs`, `board.rs`, `protocol.rs`): validate & store `prd_id` on `QueueItem` / `Post`; inject `format_prd_prompt` in `try_deliver` and `chat_post` outgoing messages while keeping `prompt-history.json`, queue preview/edit, cancel/restore, and `SteerFailed` clean; update `PROTOCOL.md` with `"prd"` field and `## PRDs` conventions. | M25.2b–d, M25.3b |
| **M25-B05** | BE | Engine integration test suite (`am-engine/tests/prd_flow.rs`): create (template/blank, monotonic IDs), edit/rename/status/archive/delete (with card unlink & pref reset), SHA-256 disk conflict refusal, >1 MiB & invalid UTF-8 refusal, Normal vs PRD dev prompt delivery (Send + Steer + attachments + Chat), clean prompt history & queue edit/cancel/restore, `Card.prd` persistence & concurrent agent `tasks.json` safety, `PROTOCOL.md` check, `error_codes_tests` live verification. | All M25 backend |

### Frontend (`am-app`)
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M25-F01** | FE | Bridge, model, state, and FakeBackend (`prd.rs`, `prd_map.rs`, `fake_prd.rs`, `model.rs`, `model/board.rs`, `model/queue.rs`, `bridge.rs`, `cmd.rs`, `engine_backend.rs`, `fake*`, `app/update/prd.rs`, `tick.rs`, `app/state.rs`): wire `FloorSnapshot.prds`, `CardView.prd`, `QueueItem.prd_id`, `EngineEvent::Prd`, per-floor `App::prd_ui`, and full `FakeBackend` PRD simulation. | All M25 UI |
| **M25-F02** | FE | PRD Creator & Editor screen (`Screen::Prds`, `screens/prd.rs`, `app/view.rs`): sidebar `◫ PRDs` entry, PRD list + status filter + empty state, Create modal (From template / Blank), structured editor (metadata bar, section tree with `###` sub-sections, 12-section catalog picker, custom section add, List/Description guards, `"Kept as written"` chip, Preview via `md.rs`, M24-HF1 guarded external open, Conflict banner + Compare diff, Delete modal with linked-card warning). Zero `am_core`/`am_engine` imports. | M25.1c–g |
| **M25-F03** | FE | Composer PRD Development Mode (`composer.rs`, `screens/composer.rs`, `screens/chat.rs`, `screens/queue.rs`, `screens/floor_win.rs`, `screens/popout.rs`, `app/update/composer.rs`, `chat.rs`, `moved_win.rs`): `Normal \| PRD dev` strip, `ctx.prds`-scoped picker (zero `app.floor` reads!), empty/archived warnings, persisted `PrdSetComposerPref`, `OpenInMainTarget::Prd` from Moved/Pop-out, Chat & Queue `PRD-N` badges, narrow-width responsive check. | M25.2a–f |
| **M25-F04** | FE | Board & Plan PRD linkage (`screens/board.rs`, `screens/plan.rs`, `app/update/board.rs`): Board PRD parent summary strip (`done/total` progress), PRD filter & `Columns \| By PRD` view, card PRD badges, Card Detail & New Card PRD pickers, clean no-PRD state; Plan right-rail `PRDs` panel with progress, matched `board.md` milestones, and quick actions (`Open / Edit`, `Cards`, `Develop with lead`). | M25.3c–e |
| **M25-F05** | FE | Frontend unit & FakeBackend test suite (`app/prd_tests.rs`): PRD CRUD + catalog + custom sections + byte-exact preview + conflict compare + delete unlink, Composer Normal vs PRD dev (Send/Steer/Chat/empty/archived/persistence), strict M24b multi-window isolation (Window B PRD selection never affects Window A or Main), Board parent strip/filter/group-by-PRD/assign/clear, Plan PRD panel & milestone links, M24-HF1 external-open guard. | All M25 frontend |

### Verification & Release
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M25-T01** | TST | Automated workspace suite: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `--no-default-features` clippy (`am-engine`, `am-app`), `am-core`, `am-engine --lib` + `prd_flow` + `error_codes` + regression flows (`--test-threads=1`), `am-app --bins`. Verify static boundary (zero `am_core`/`am_engine` imports in `screens/*`), M24-HF1 no-console / no-Explorer checks, and `%TEMP%/.agentmonitor` absent. | All automated |
| **M25-T02** | TST | Real-file & end-to-end verification: create PRD from template & blank on disk, verify byte-exact untouched round-trip, trigger disk-conflict refusal, verify real PTY prompt delivery in Normal vs PRD dev mode (checking exact wrapper text + clean `prompt-history.json`), verify `tasks.json` `"prd": "PRD-1"` concurrent safety and `PROTOCOL.md` output. | M25.1e, M25.2b–c, M25.3a–b |
| **M25-T03** | TST | `AM_DEMO=1` smoke verification & screenshots (dark/light if non-intrusive) -> `app/docs/test-report-m25.md`. | UI acceptance |
| **M25-R01** | REV | Code review against `plan-m25.md`, `architecture.md`, M24-HF1, and M24b isolation rules -> `app/docs/review-m25.md`. | MERGE-READY |

---

## 8. Acceptance Criteria and Test Matrix

### 8.1 Acceptance Criteria

| Code | Criterion | Verification |
|---|---|---|
| **M25.1a** | Multiple PRDs per folder are stored under `<project>\.agentmonitor\prds\` (`index.json` + `PRD-<N>.md`) with monotonically increasing IDs (`PRD-1`, `PRD-2`, ...) that never reuse deleted IDs; all writes are atomic (`fsutil::atomic_write*`). | Unit (`am-core/prd.rs`) + Flow (`prd_flow.rs`) |
| **M25.1b** | PRD status lifecycle supports `Draft`, `Active`, `Done`, and `Archived`, plus metadata (`title`, `owner`, `targetMilestone`, `createdAt`, `updatedAt`); renaming keeps `PRD-<N>.md` filename stable. | Unit + Flow (`prd_flow.rs`) |
| **M25.1c** | Creator supports **From template** (pre-filled with all 12 industry best-practice sections including `### In Scope (MVP)` / `### Out of Scope / Future Phases`) and **Blank** (empty doc with interactive 12-section recommended catalog picker and custom sections). | Unit + UI (`prd_tests.rs`) |
| **M25.1d** | Structured editor cleanly reuses `am-core::workflow` Markdown primitives (zero breakage to M24a/M24-HF2): custom sections (List or Description), `###` sub-sections, reorder/remove, Markdown preview, `"Kept as written"` chip, and **byte-exact round-trip** (`render(&parse(s)) == s`) for untouched sections. | Unit (`am-core/prd.rs`) + Flow + UI |
| **M25.1e** | Open enforces 1 MiB cap and UTF-8 validity; Save enforces SHA-256 disk-conflict guard (writes zero bytes on mismatch, offers Reload and Compare line diff); Archive preserves file & card links; Delete removes file & index entry, clears composer prefs, and unlinks `tasks.json` cards after confirmation showing linked count. | Flow (`prd_flow.rs`) + UI (`prd_tests.rs`) |
| **M25.1f** | Strict architecture boundary: `screens/prd.rs` (and all `screens/*`) imports zero `am_core`/`am_engine`; `am-app` performs zero PRD disk I/O; "Open in editor" is M24-HF1 guarded under `cfg!(test) || AM_DEMO`; `Floor::update_runtime` untouched. | Static audit (`M25-T01`, `M25-R01`) |
| **M25.2a** | Composer shows `Normal \| PRD dev` selector; Normal mode preserves exact existing prompt injection (zero bytes added); PRD dev mode lets user pick a targetable (`Draft`/`Active`) PRD in the current folder or shows empty state with `+ Create PRD` CTA (Send disabled). | UI (`prd_tests.rs`) + Flow |
| **M25.2b** | Engine injects the structured `[PRD-N Development Mode]` wrapper (ID, title, status, absolute file path, directive referencing `tasks.json` `"prd": "PRD-N"` and `board.md`) at delivery time (`try_deliver` / `chat_post`) for both **Send** and **Steer**, composing cleanly with attachments. | Unit (`am-core`) + Flow (`prd_flow.rs`) |
| **M25.2c** | Queue preview shows clean user text + `PRD-N` badge; Queue Edit edits only user text; `prompt-history.json` stores clean user text; Cancel/Restore (`ResendCancelled`) and `SteerFailed` restore clean user text without double-wrapping; `clear_after_send` keeps PRD Development Mode active across turns. | Flow (`prd_flow.rs`) + UI (`prd_tests.rs`) |
| **M25.2d** | Chat top-level composer supports `Normal \| PRD dev` (excluded on card-question replies), tags sent posts with `PRD-N`, and wraps routed agent inbox messages identically. | Flow (`prd_flow.rs`) + UI |
| **M25.2e** | Selected mode and PRD persist per floor and target (`<agent_id>` / `"chat"`) in `.agentmonitor/prds/index.json` across restarts; deleted PRDs reset cleanly to Normal; archived/done PRDs show an explicit inline warning and block send until changed or restored. | Flow (`prd_flow.rs`) + UI (`prd_tests.rs`) |
| **M25.2f** | Full M24b multi-window isolation: composer reads PRDs from `ctx.prds` (`floor_snapshot_by_id(ctx.floor)`), never `app.floor`; toggling mode or selecting a PRD in Moved Window B or Pop-out never leaks into Window A or Main; `Open ↗` / `+ Create PRD` from secondary windows opens `Screen::Prds` in Main on the owning tab; narrow 460 px layout wraps without clipping. | UI (`prd_tests.rs`) + Review |
| **M25.3a** | `Card.prd: Option<String>` (`skip_serializing_if = "Option::is_none"`) is backward-compatible with pre-M25 `tasks.json`, normalizes case (`prd-1` → `PRD-1`), supports UI create/assign/change/clear via `BoardCreate` / `BoardEdit` under `tasks.json.lock`, and preserves concurrent agent edits. | Unit (`board.rs`) + Flow (`prd_flow.rs`) |
| **M25.3b** | Generated `PROTOCOL.md` documents `"prd": "PRD-N"` on `tasks.json` cards, `.agentmonitor/prds/` read-only PRD files, and the `board.md` milestone `PRD-N` reference convention. | Unit (`protocol.rs`) + Flow |
| **M25.3c** | Task Board (`screens/board.rs`) stays clean when no PRDs exist (only subtle `◫ PRDs` header button); when PRDs exist, renders PRD parent summary strip with live `done/total` progress, PRD filter & `Columns \| By PRD` view, card `PRD-N` badges, and PRD picker in Card Detail and New Card modal. | UI (`prd_tests.rs`) |
| **M25.3d** | Plan (`screens/plan.rs`) stays clean when no PRDs exist; when PRDs exist, surfaces folder PRDs alongside `board.md` with linked card progress, auto-matched `board.md` milestone headings (`find_plan_milestones`), and quick actions (`Open / Edit`, `Cards`, `Develop with lead`). | Unit (`am-core`) + UI (`prd_tests.rs`) |

---

## 9. Risks & Edge Cases

1. **Multi-Window Isolation (M24b regression risk):**
   - *Risk:* Reading `app.floor.prds` inside `screens/composer.rs` would display Folder A's PRDs inside Folder B's moved floor window or pop-out.
   - *Mitigation:* Pass `prds: &'a PrdSummaryList` explicitly on `ComposerCtx` sourced from `floor_snapshot_by_id(ctx.floor)`, route all composer PRD messages through `origin_msg(origin, agent, m)`, and verify cross-window non-leakage in `app/prd_tests.rs`.
2. **Double-Wrapped Prompts on Retry / Edit / Restore / History:**
   - *Risk:* Injecting PRD boilerplate on the UI side would pollute `prompt-history.json`, clutter the 90-char queue preview, and double-wrap prompts after `CancelTurn` → `ResendCancelled` or `SteerFailed`.
   - *Mitigation:* Store `prd_id: Option<String>` separately on `QueueItem` and wrap exclusively inside `am-engine` at `try_deliver` / `chat_post` routing time.
3. **Concurrent Edits to `tasks.json` & External Edits to `PRD-<N>.md`:**
   - *Risk:* Agents edit `tasks.json` directly while the user assigns/clears `Card.prd` or deletes a PRD; users may edit `PRD-1.md` in an external editor while it is open in Agent Monitor.
   - *Mitigation:* All `tasks.json` mutations use `with_board` (`tasks.json.lock` + re-read + `atomic_write_json`); all `PRD-<N>.md` saves verify SHA-256 against `expect_hash` before writing a single byte and emit `SaveConflict` with Reload/Compare.
4. **Large PRDs & FloorView Tick Bloat:**
   - *Risk:* Putting full PRD Markdown contents in `FloorView` would bloat every 66 ms UI snapshot / `emit_view`.
   - *Mitigation:* `FloorView.prds` carries only lightweight `PrdSummary` metadata + `composer_prefs`; full Markdown bodies load on-demand via `PrdOpen` and cap at `1 MiB` (`MAX_PRD_BYTES`).
5. **Submit-Proof Matching on Repeated PRD Prompts:**
   - *Risk:* Identical prefix lines could confuse naive terminal snippet detection.
   - *Mitigation:* Line 1 begins with `[{id} Development Mode]`, and `queue.rs` already computes `snippet_before` and `history_before` baselines prior to `inject_begin`; `prd_flow.rs` tests two back-to-back PRD prompts on a real PTY shell.
6. **M24-HF1 No-Console / No-Explorer Hygiene & Error Code Audit:**
   - *Risk:* Unguarded `open::that` in tests spawns File Explorer/editor; unused `errcode::CODES` entries fail `error_codes_tests`.
   - *Mitigation:* Guard external open under `cfg!(test) || AM_DEMO`; raise every `prd.*` code in `am-engine/src/prd.rs`; zero `Command::new` subprocesses added.

---

## 10. Open Questions for the User Review Gate

Implementation waits for your approval of this plan and the Designer's mockups. Unless you ask to change any item below, implementation will follow the **Recommended** defaults.

| # | Decision | Recommended default |
|---|---|---|
| **OQ1** | **On-disk PRD location:** Store PRDs inside `<project>\.agentmonitor\prds\` (clean, git-excluded, matches `board.md`/`tasks.json`/`savedconfig.md`, readable by all agents via absolute path) or `<project>\prds\` (git-tracked in the project repo)? | **`<project>\.agentmonitor\prds\`** (keeps user repos free of untracked files while giving every agent and worktree temp exact absolute paths). |
| **OQ2** | **Chat composer PRD Development Mode:** Include the `Normal \| PRD dev` selector in the shared **Chat** top-level composer (`screens/chat.rs`) in addition to terminal composers (Floor, Detail, Pop-out, Moved Floor Window), or terminal composers only? | **Include Chat top-level composer too** (uniform workflow whether prompting `lead` via Chat or terminal; excluded on card-question replies). |
| **OQ3** | **Targetable PRD statuses in PRD dev mode:** Allow targeting **`Draft` and `Active`** PRDs only (blocking accidental prompts against `Done`/`Archived` PRDs until reactivated), or allow `Done` PRDs too? | **`Draft` and `Active` only** (prevents accidental work on completed/archived PRDs; reactivating takes one click). |
| **OQ4** | **Deleting a PRD with linked Board cards:** Automatically clear `"prd"` on linked cards in `tasks.json` upon confirmed delete (promoting **Archive** to preserve history), or leave dangling `"PRD-N (deleted)"` badges on cards? | **Automatically clear `"prd"` on linked cards** (delete dialog shows exact linked-card count and offers **Archive instead**). |
| **OQ5** | **Sidebar placement & milestone packaging:** Place `◫ PRDs` in the **Floor** sidebar section (below `¶ Plan`, above `Workflow`) and ship M25 as **one milestone** (all 3 pillars together, parallel Backend/Frontend) rather than splitting M25a/M25b? | **Yes to both** (`◫ PRDs` below `Plan`, shipped as one cohesive milestone M25). |
