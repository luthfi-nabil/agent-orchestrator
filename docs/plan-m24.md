# Milestone 24: Project Workflow File (AGENTS.md) and Folder in Its Own Window

Card `AMN-76`. Written 2026-12-18 by the Planner (`m24-plan`).
Scope: `am-core`, `am-engine`, `am-app` (no `web-app` parity unless asked).
Evidence base: `app/docs/review-m24-scope.md` (G1–G8, §4 mockup plan, §5 decisions), `app/docs/architecture.md`, `app/docs/plan-m23a.md`, `app/docs/research-subscriptions.md`, the user's example file (`.agentmonitor/agents/lead/attachments/q-ed56e5199b/CLAUDE.md`), and direct source reads.
Claims not confirmed in code or probes are marked **[U]** (unverified).

**Review gate:** Wait for the user to approve this plan and the Designer's four mockups (`app/design/workflow-flag-m24.html`, `workflow-creator-m24.html`, `workflow-editor-m24.html`, `window-move-m24.html`, `styles-m24.css`; card `AMN-77`) before starting code. Once approved, `M24a-S01` (spikes) and M24a build start first.

**M23a coordination:** Another team is finishing M23a right now (`AMN-73` backend, `AMN-74` frontend done in tree: `TAB_W = 214.0`, `working_now` / `working_hold_until`, `CancelTurn`, `Cancels`, `EventKind::Cancel`). M24a does not alter composer width, Cancel, or tab working/idle logic; its tab flag mark sits cleanly after the M23.6 status pill and outside `combine_notifications`. M24a coding starts after M23a is validated (per board priority).

---

## 1. Goal, Split, and Settled User Decisions

Milestone 24 delivers two independent features split into two parts:

- **Part M24a (Workflow file — detailed in sections 2–8, built first):**
  1. Detect missing root workflow files (`CLAUDE.md`, `AGENTS.md`, `.claude/CLAUDE.md`) with fixed case-insensitive names (no AI, no `regex` crate) and show a dismissible flag per folder.
  2. Create and edit `AGENTS.md` (or existing `CLAUDE.md` / `.claude/CLAUDE.md`) with a structured section editor (Intro + `#`/`##` sections, List or Description modes, generic template, live preview, save review with diff, hash conflict check, atomic write) that preserves unedited sections byte for byte.
  3. Reach every provider reliably: `@AGENTS.md` bridge in the folder's own `CLAUDE.md` (never a parent folder), conditional `GEMINI.md` bridge after spike, start-brief fallback line for every provider, queued re-read note to running agents, and a "Read by" indicator per provider.
- **Part M24b (Folder in its own window — outline in section 9, to be detailed later):**
  - Move one folder tab into a reduced floor window (agents, terminal, composer, Move back, Open in main window); closing the moved window rejoins the tab in place while agents keep running; closing the main window quits all after one confirmation.

### Settled User Decisions (Accepted 2026-12-18)

The user accepted all 11 recommended decisions from `app/docs/review-m24-scope.md` §5:

| # | Decision | Settled choice |
|---|---|---|
| D1 | Closing a moved window | Returns the folder to the main tab bar in place; agents keep running. |
| D2 | Restoring moved windows after restart | No; all folders come back as tabs in one main window. |
| D3 | Moved window size and position | Remembered per folder; reused next time that folder is moved. |
| D4 | `CLAUDE.md` bridge on saving `AGENTS.md` | Yes, create or prepend `@AGENTS.md` in the folder's own `CLAUDE.md` (tick box default on in save review). Never edit a parent folder's file. |
| D5 | Running agents after a save | Send a queued re-read note to running agents (tick box default on). No forced restart. |
| D6 | Moved window content | Reduced floor window (agents, terminal, composer; other screens open in main window). |
| D7 | Provider reach display ("Read by: Claude ✓ · agy ✗") | Shown in editor and save review; on the floor banner/header when half-covered. |
| D8 | Files that silence the missing-workflow flag | Root `CLAUDE.md`, root `AGENTS.md`, and `.claude/CLAUDE.md` (case-insensitive). |
| D9 | Closing main window with moved windows open | Quit everything after one confirmation (recording confirmation first if active). |
| D10 | Split M24 into M24a and M24b | Yes; M24a first. |
| D11 | `GEMINI.md` bridge (`@AGENTS.md`) | Only when the floor has a Gemini agent **and** spike `M24a-S01` confirms `@` import works. |

---

## 2. Part M24a — Spikes First (`M24a-S01`)

Run these short CLI probes **before** finalizing `am-engine/src/workflow.rs` bridge and running-agent copy. Each probe runs in a fresh scratch folder under `%TEMP%` (deleted afterwards) and never touches the running Agent Monitor or its agents.

| Probe | Question to answer | How to test | Impact on M24a |
|---|---|---|---|
| **S01a — Claude resume & clear** | Does Claude Code (2.1.352) re-read `CLAUDE.md` (and `@AGENTS.md`) on `--resume <id>` and on `/clear`? **[U]** | 1. Scratch folder with `AGENTS.md` (codeword `ALPHA`) + `CLAUDE.md` (`@AGENTS.md`). Start session, confirm Claude sees `ALPHA`, capture session id.<br>2. Change `AGENTS.md` to `BETA`. Run `claude --resume <id> -p "What is the codeword in AGENTS.md?"`. Record whether it sees `BETA` or `ALPHA`.<br>3. In an interactive session (or PTY harness), run `/clear` after changing `ALPHA` -> `BETA` and ask for the codeword. | Determines whether the save-review hint tells Claude users that resume/clear picks up changes or only a re-read note / fresh start does. |
| **S01b — Gemini `@` import** | Does Gemini CLI (0.71.1) follow `@AGENTS.md` inside `GEMINI.md`? **[U]** | Scratch folder with `AGENTS.md` (codeword `GAMMA`) + `GEMINI.md` containing `@AGENTS.md`. Run `gemini -p "What is the codeword?"` (if logged in; otherwise record login blocked / **[U]**). | Controls `GEMINI_IMPORT_VERIFIED` constant in `am-core/src/workflow.rs` (D11): if `[V]` yes, enable the `GEMINI.md` bridge option when a floor has a Gemini agent; if no or `[U]`, keep it disabled and rely on the start-brief line. |
| **S01c — Cursor CLI** | Is `cursor-agent` installed on this PC? If yes, does it read `AGENTS.md`? **[U]** | Check `which cursor-agent`. If absent, record "not installed [U]". If installed, run the codeword check in an `AGENTS.md`-only scratch folder. | Keeps `cursor` reach as `Unverified` unless confirmed `[V]`. |

**Where spike results go:**
Append a new section `## 7. Project instruction files per provider (2026-12-18, M24)` to `app/docs/research-subscriptions.md` recording:
- The confirmed G1 table (Claude 2.1.352: 5 cases, parent `CLAUDE.md` overrides child `AGENTS.md`, `@AGENTS.md` bridge works `[V]`).
- The confirmed G2 table (Claude `[V]`, agy 1.6.0 `[V]`/`[I]`, Gemini 0.71.1, OpenCode 2.3.2, Codex 0.172.0, Cursor `[U]`).
- The results of S01a, S01b, and S01c with CLI version, exact commands, and `[V]` / `[I]` / `[U]` labels.

---

## 3. Part M24a — Core Formats and Pure Rules (`am-core`)

All pure parsing, rendering, templating, diffing, bridge planning, and provider-reach rules live in a new module `app/crates/am-core/src/workflow.rs` (zero processes, zero UI, zero new external crates; `am-core/Cargo.toml` stays unchanged).

### 3.1 File Names and Limits

- `pub const MAX_FILE_BYTES: u64 = 1_048_576;` (1 MiB; files larger than this are refused on open).
- Allowed workflow targets (no arbitrary paths accepted by commands):
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
  #[serde(rename_all = "camelCase")]
  pub enum WorkflowTarget {
      AgentsMd,     // <root>/AGENTS.md
      ClaudeMd,     // <root>/CLAUDE.md
      DotClaudeMd,  // <root>/.claude/CLAUDE.md
  }
  ```
- Name matchers (plain ASCII case-insensitive comparison — exact equivalent of `(?i)^(claude|agents)\.md$`, no `regex` crate needed, G5):
  - `pub fn is_agents_md_name(name: &str) -> bool { name.eq_ignore_ascii_case("AGENTS.md") }`
  - `pub fn is_claude_md_name(name: &str) -> bool { name.eq_ignore_ascii_case("CLAUDE.md") }`
  - `pub fn is_gemini_md_name(name: &str) -> bool { name.eq_ignore_ascii_case("GEMINI.md") }`
  - `pub fn is_root_workflow_name(name: &str) -> bool { is_agents_md_name(name) || is_claude_md_name(name) }`
  - Note: `CLAUDE.local.md` and `GEMINI.md` do **not** silence the missing-workflow flag (G7, D8).

### 3.2 Document Model and Parse Rules (`parse(&str) -> WorkflowDoc`)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineEnding { Crlf, Lf }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListStyle { Dash, Asterisk, Numbered }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SectionBody {
    List { style: ListStyle, items: Vec<String> },
    Description {
        /// Body text with normalized `\n` line endings for editing in `text_editor`.
        text: String,
        /// True when body has tables, fenced code, `###` sub-headings, nested lists,
        /// quotes, or other non-flat syntax ("Kept as written" chip in editor).
        kept_verbatim: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    /// Stable client-side id (e.g. `s0`, `s1`, ...).
    pub id: String,
    /// `0` = Intro preamble before the first `#`/`##` heading; `1` = `# `; `2` = `## `.
    pub level: u8,
    /// Heading text without leading `# ` / `## ` and without trailing EOL. Empty when `level == 0`.
    pub title: String,
    pub body: SectionBody,
    /// Exact original slice of the file (excluding file BOM) covering this section's heading,
    /// body, original line endings, and trailing blank lines. Empty for newly added sections.
    pub raw: String,
    /// False on parse. Set true when the user edits body or switches List/Description.
    /// Rename-only edits can keep `body_dirty == false` and splice only the heading line.
    pub dirty: bool,
    /// True when only the heading text was renamed on an otherwise unedited section.
    #[serde(default)]
    pub title_dirty: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDoc {
    pub has_bom: bool,
    pub eol: LineEnding,
    pub ends_with_newline: bool,
    pub sections: Vec<Section>,
}
```

**Exact split rules (G4):**
1. **BOM:** If input starts with `\u{FEFF}`, set `has_bom = true` and slice off those 3 UTF-8 bytes before scanning.
2. **Line endings:** Scan raw lines preserving each line's exact ending (`\r\n`, `\n`, or none on the last line). Set `eol = Crlf` if `\r\n` count >= `\n`-only count (for empty files, default `Crlf` on `cfg!(windows)` else `Lf`). Set `ends_with_newline` from whether the stripped input ends with `\n`.
3. **Fence tracking:** Track fenced code blocks outside/inside:
   - Opener: 0–3 leading spaces followed by 3+ backticks (`` ``` ``) or 3+ tildes (`~~~`). (For backtick fences, info string must not contain backticks, matching CommonMark.)
   - Closer: 0–3 leading spaces followed by at least as many of the **same** fence char, followed only by optional spaces/tabs to end of line.
4. **Section boundaries:** A new section starts **only** on a line **outside** a fenced code block that begins at column 0 with `"# "` (`level = 1`) or `"## "` (`level = 2`).
   - `### ` and deeper headings stay inside the current section's body.
   - `#hashtag` (no space after `#`) and indented lines stay inside the current section's body.
   - Setext headings (`Title\n===` or `Title\n---`) are NOT split and stay verbatim inside their section's body.
5. **Intro section:**
   - Any text before the first `# `/`## ` heading (including YAML front matter `---` blocks) becomes a `level = 0` section at index 0.
   - When the file begins directly with `# <Project title>` followed by an intro paragraph (as in the user's example `CLAUDE.md` and the creator template), section 0 is `level = 1` (`title = "Agent Monitor workspace"`, body = intro paragraph). The UI labels a leading `level = 0` or `level = 1` section as **Intro** in the section list.
   - If the file is completely empty, `sections` is empty (0 sections) and `render(parse("")) == ""`.

### 3.3 List vs Description Rules (G4)

When parsing a section's body lines (excluding the heading line and excluding trailing blank lines, which remain part of `raw`):

- **Empty body** (only blank lines or nothing): opens as `Description { text: "", kept_verbatim: false }`.
- **Flat List check:** Opens as `SectionBody::List { style, items }` **iff** there is at least 1 non-blank line AND **every** non-blank line has **zero leading whitespace** and matches the **same** marker:
  - `Dash`: starts with `"- "` (exact ASCII hyphen + single space; does not match `"---"`). Item text = remainder after `"- "`.
  - `Asterisk`: starts with `"* "` (exact ASCII asterisk + single space). Item text = remainder after `"* "`.
  - `Numbered`: starts with 1+ ASCII digits followed by `". "` (e.g. `"1. "`, `"12. "`). Item text = remainder after `". "`.
  - If **any** line is indented (nested bullets, wrapped continuation lines), or mixes markers (`- ` and `1. `), or is a paragraph / table / code fence / `### ` sub-heading / blockquote -> opens as `SectionBody::Description`.
- **`kept_verbatim` flag** on `Description`: set `true` when any line in the body contains:
  - a fenced code block (` ``` ` / `~~~`),
  - a sub-heading (`###`+),
  - a pipe table row (`|...|` with a `|---` separator),
  - an indented list item (`  - `, `   - `, `    - `, `  1. `),
  - a blockquote (`> `), or
  - a setext underline (`===` / `---` beneath a text line).
- **Verified against the user's example file (`.agentmonitor/agents/lead/attachments/q-ed56e5199b/CLAUDE.md`, 181 lines, CRLF):**
  - Section 0 (`# Agent Monitor workspace`, lines 1–4): `level = 1`, `Description` (`kept_verbatim: false`, plain intro paragraph).
  - Section 1 (`## Rules`, lines 5–19): `level = 2`, `Description` (`kept_verbatim: true` — lines 12–15 have 2-space nested bullets).
  - Section 2 (`## Agents`, lines 20–45): `level = 2`, `Description` (`kept_verbatim: true` — has `### Model reference` and markdown table).
  - Section 3 (`## Work queue`, lines 46–55): `level = 2`, `Description` (`kept_verbatim: true` — line 50 has a 3-space nested bullet under `2.`).
  - Section 4 (`## Features and acceptance criteria`, lines 56–164): `level = 2`, `Description` (`kept_verbatim: true` — numbered items with 3- and 4-space nested bullets).
  - Section 5 (`## Priority order (set by the user 2026-11-14)`, lines 165–172): `level = 2`, `Description` (`kept_verbatim: true` — no blank line after heading + nested bullets on lines 167–170).
  - Section 6 (`## Specs`, lines 173–181): `level = 2`, `List { style: Dash, items: 7 items }` (every non-blank line is a flat top-level `- ` bullet).
  - *(Note: `review-m24-scope.md` §4.3 state 2 casually mentioned `"Work queue" as Numbered List`; direct inspection of line 50 of the example file confirms `Work queue` has a nested bullet under item 2, so under G4 Rule 3 it safely opens as `Description` (`kept_verbatim: true`) while `Specs` opens as a flat `Dash` List. Unit tests must assert this exact verified breakdown plus a separate fixture with a pure flat numbered list!)*

**List ↔ Description conversion helpers (pure functions in `am-core/src/workflow.rs`):**
- `pub fn list_to_description(style: ListStyle, items: &[String]) -> String`: formats each item with its marker (`- `, `* `, or `{i+1}. `) joined by `\n`.
- `pub fn can_convert_to_list(text: &str) -> Option<(ListStyle, Vec<String>)>`: returns `Some((Dash, vec![]))` if `text.trim().is_empty()`, else returns `Some((style, items))` iff every non-blank line matches the flat list check above; returns `None` otherwise (UI disables the List switch with tooltip `"Text has more than list items"`).

### 3.4 Byte-Exact Render (`render(&WorkflowDoc) -> String`)

1. Start `out` with `"\u{FEFF}"` iff `doc.has_bom`.
2. Let `eol_str = match doc.eol { Crlf => "\r\n", Lf => "\n" }`.
3. For each `(idx, sec)` in `doc.sections.iter().enumerate()`:
   - **Unedited (`!sec.dirty && !sec.title_dirty && !sec.raw.is_empty()`):**
     - Push `sec.raw` **verbatim** (zero reformatting, preserves exact CRLF/LF/mixed endings, trailing blank lines, and no-blank-line headings like `## Priority order`).
   - **Rename only (`!sec.dirty && sec.title_dirty && !sec.raw.is_empty() && sec.level > 0`):**
     - Replace only the first line of `sec.raw` with `format!("{} {}{orig_first_eol}", "#".repeat(sec.level as usize), sec.title)` and keep the rest of `sec.raw` byte for byte.
   - **Edited or newly added (`sec.dirty || sec.raw.is_empty()`):**
     - Format heading (if `sec.level > 0`): `"{hashes} {title}{eol_str}"`.
     - Format body:
       - `List { style, items }`: filter empty trailing rows only if all empty? No: keep non-empty items (skip blank rows only on trim? Better: drop completely empty list rows on render only? Wait: preserve every row user typed, skipping nothing, or trim whitespace-only rows — specify: render every row in `items` as `"{marker}{line}"`, stripping any `\r`/`\n` inside a row; if `items` is empty, emit heading only).
       - `Description { text, .. }`: split `text` on `\n` (stripping `\r`) and join with `eol_str`. Never re-flow or wrap text.
     - If `sec.level > 0` and body is non-empty, insert one blank line (`eol_str`) between heading and body.
     - For non-last sections (`idx + 1 < doc.sections.len()`), ensure the section ends with a blank separator line (`eol_str` + `eol_str`, unless the body was empty in which case heading + `eol_str` + `eol_str`).
     - For the last section, end with `eol_str` iff `doc.ends_with_newline` (for newly created docs, `ends_with_newline = true`).
   - **Edge case — deleting the last section or inserting after an unedited last section that lacked a trailing newline:** If section `idx` is unedited and `idx + 1 < doc.sections.len()` and `out` does not end with `\n`, append `eol_str` + `eol_str` before the next section so headings never concatenate onto the previous line.
4. **Hard invariant:** `render(&parse(s)) == s` byte-for-byte for every valid UTF-8 input `s` (proven by unit tests on the 181-line example file and all edge-case fixtures).

### 3.5 Templates (`default_template` and `empty_template`)

- `pub fn default_template(project_name: &str, eol: LineEnding) -> WorkflowDoc`:
  Generic workflow modeled on the example (no Agent Monitor specifics, no provider or model names, placeholders in `<angle brackets>`, matching `review-m24-scope.md` §4.2):
  - `# <Project name>` (uses `project_name` if non-empty, else `<Project name>`) + Intro (`Description`): `<One line: what this project is.>`
  - `## Rules` (`List`, `Dash`):
    - `Code goes in <folder>.`
    - `Write progress in <folder>, one file per agent per day.`
    - `Never commit; the user commits.`
    - `Ask before deleting files or running anything that cannot be undone.`
    - `When all tasks are done, remove the agents you created.`
  - `## Agents` (`List`, `Dash`):
    - `Planner: turns the request into a step-by-step plan with tasks.`
    - `Designer: designs the screens as mockups (only when there is UI).`
    - `Developer: builds from the plan and mockups.`
    - `Tester: tests each acceptance criterion; reports pass or fail per criterion.`
    - `Reviewer: reviews the code against the plan; blocks until issues are fixed.`
    - `Documentation: keeps progress notes and user docs current.`
  - `## Work queue` (`List`, `Numbered`):
    - `Planner`
    - `Designer (only when the task has UI). No code starts until the user approves the plan and mockups.`
    - `Developers`
    - `Tester`
    - `Reviewer`
    - `Documentation`
  - `## Features and acceptance criteria` (`Description`):
    - `1. **<Feature>**\n   - <What must be true for it to be done.>`
  - `## Specs` (`List`, `Dash`):
    - `Plan: <docs/plan.md>`
    - `Build and run: <docs/run.md>`
- `pub fn empty_template(project_name: &str, eol: LineEnding) -> WorkflowDoc`:
  - `# <Project name>` + empty Intro `Description`, ready for **+ Section**.
- `pub fn has_placeholder(text: &str) -> bool`: detects `<...>` placeholder tokens so the UI can highlight unreplaced placeholders.

### 3.6 Line Diff (`diff_lines` and `diff_hunks`)

Pure Rust line diff in `am-core/src/workflow.rs` (zero new dependencies; Myers or DP LCS with safe fallback for very large files > 4,000 lines):
- `pub enum DiffKind { Context, Added, Removed }`
- `pub struct DiffLine { pub kind: DiffKind, pub old_line: Option<usize>, pub new_line: Option<usize>, pub text: String }`
- `pub struct DiffHunk { pub header: String, pub lines: Vec<DiffLine> }`
- `pub fn diff_hunks(old: &str, new: &str, context: usize) -> Vec<DiffHunk>` (default `context = 3` lines around changes). Used both in the Save Review dialog and the Conflict Compare view.

### 3.7 Bridge Planning (`plan_bridge`)

Pure function used for `CLAUDE.md` (and `GEMINI.md` if `M24a-S01` confirms `@AGENTS.md`):
```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BridgeAction {
    /// Target file does not exist; saving creates it with `@AGENTS.md`.
    Create,
    /// Target file exists without `@AGENTS.md`; saving prepends `@AGENTS.md` at the top.
    Prepend,
    /// Target file already imports `@AGENTS.md`; no write needed.
    AlreadyPresent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgePlan {
    pub file_name: String, // "CLAUDE.md" or "GEMINI.md"
    pub action: BridgeAction,
    /// Resulting file text when action != AlreadyPresent.
    pub new_text: Option<String>,
}
```
- `has_agents_import(content: &str) -> bool`: strips optional UTF-8 BOM, scans lines **outside** fenced code blocks, returns `true` if any line trimmed equals `"@AGENTS.md"` (case-insensitive on filename, i.e. starts with `@` and remainder `eq_ignore_ascii_case("AGENTS.md")` or `"./AGENTS.md"`).
- `plan_bridge(file_name: &str, existing: Option<&str>, default_eol: LineEnding) -> BridgePlan`:
  - `None` -> `Create`, `new_text = Some(format!("@AGENTS.md{eol}"))`.
  - `Some(s)` if `has_agents_import(s)` -> `AlreadyPresent`, `new_text = None`.
  - `Some(s)` otherwise -> `Prepend`: preserve UTF-8 BOM at byte 0 if present, detect `s`'s own line ending, prepend `"@AGENTS.md{eol}{eol}"` before the remaining bytes (if `s` is empty/whitespace, just `"@AGENTS.md{eol}"`).
- **Hard rule:** The engine passes ONLY the folder's own `<project>/CLAUDE.md` (or `<project>/GEMINI.md`) to `plan_bridge`. Parent folders are never modified.

### 3.8 Provider Reach ("Read by")

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReachState {
    /// CLI reads the workflow file directly (or via confirmed `@AGENTS.md` bridge).
    Reads,
    /// CLI does not read the present file automatically (only start-brief fallback reaches it).
    NotRead,
    /// Provider uses start brief only (`custom`).
    ViaBrief,
    /// Provider CLI not verified yet (`cursor`, or `gemini` if S01b is unverified).
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderReach {
    pub provider: String, // canonical id: "claude", "antigravity", "gemini", ...
    pub label: String,    // short display name: "Claude", "agy", "Gemini", "OpenCode", "Codex", "Cursor", "Custom"
    pub state: ReachState,
    pub detail: String,   // e.g. "reads CLAUDE.md -> @AGENTS.md", "does not read CLAUDE.md"
}
```

`pub fn compute_reach(providers: &[String], facts: &ScanFacts, gemini_import_verified: bool) -> Vec<ProviderReach>`:
- **`claude`:**
  - If root `CLAUDE.md` or `.claude/CLAUDE.md` exists:
    - When `AGENTS.md` also exists: `Reads` if `claude_imports_agents` (`"reads CLAUDE.md -> @AGENTS.md"`), else `NotRead` (`"CLAUDE.md overrides AGENTS.md; add @AGENTS.md"`).
    - When only `CLAUDE.md`/`.claude/CLAUDE.md` exists: `Reads` (`"reads CLAUDE.md"`).
  - Else if root `AGENTS.md` exists:
    - If `parent_claude_md.is_some()`: `NotRead` (`"parent CLAUDE.md turns AGENTS.md off; add local CLAUDE.md bridge"` — G1!).
    - Else: `Reads` (`"reads AGENTS.md"`).
  - Else: `NotRead` (`"no workflow file in this folder"`).
- **`antigravity` (`agy`):** `Reads` if root `AGENTS.md` exists (or `GEMINI.md` per strings **[I]**); else `NotRead` (`"agy reads AGENTS.md, not CLAUDE.md"` — G2!).
- **`codex`:** `Reads` if root `AGENTS.md` exists; else `NotRead` (`"Codex reads AGENTS.md, not CLAUDE.md"`).
- **`opencode` / `opencode-go`:** `Reads` if root `AGENTS.md` exists (`"reads AGENTS.md"`) or root `CLAUDE.md` exists (`"reads CLAUDE.md when no AGENTS.md"` — G2); else `NotRead`.
- **`gemini`:** If root `GEMINI.md` exists -> `Reads` (`"reads GEMINI.md"` when `AGENTS.md` absent or `gemini_imports_agents && gemini_import_verified`; if `AGENTS.md` exists and `gemini_imports_agents` is false -> `NotRead`; if `!gemini_import_verified` and `gemini_imports_agents` -> `Unverified`). If only `AGENTS.md`/`CLAUDE.md` -> `NotRead` (`"Gemini reads GEMINI.md"`).
- **`cursor`:** `Unverified` (`"cursor-agent not verified [U]"`) unless `M24a-S01c` verifies it.
- **`custom`:** `ViaBrief` (`"start brief names the file"`).

Helper `pub fn is_half_covered(facts: &ScanFacts, floor_reach: &[ProviderReach]) -> bool`: true when at least one root workflow file exists AND at least one provider used on this floor has `ReachState::NotRead`.

### 3.9 `AppState`, `EventKind`, and `errcode::CODES`

- **`am-core/src/appstate.rs`:**
  - Add field to `AppState`:
    ```rust
    /// M24.1: folders where the user dismissed the missing-workflow-file banner/flag.
    #[serde(default, rename = "workflowFlagDismissed")]
    pub workflow_flag_dismissed: Vec<String>,
    ```
  - Add methods matching `approval_for` / `set_approval` (`same_folder` comparison):
    - `pub fn is_workflow_flag_dismissed(&self, folder: &str) -> bool`
    - `pub fn set_workflow_flag_dismissed(&mut self, folder: &str, dismissed: bool)`
  - Add serde unit test proving pre-M24 `app.json` loads with `workflow_flag_dismissed == []` and round-trips cleanly.
- **`am-core/src/eventlog.rs`:**
  - Add `EventKind::Workflow` (`"workflow"`).
  - Map `EventKind::Workflow => Tap::NotShown` in `am-engine/src/activity.rs:34` (exhaustive match).
- **`am-core/src/errcode.rs`:**
  - Add to `CODES` (every code MUST be raised in `am-engine/src/workflow.rs`, checked by `am-engine/src/error_codes_tests.rs`!):
    - `("workflow.open", E, "the workflow file could not be opened")`
    - `("workflow.save", E, "the workflow file could not be saved")`
    - `("workflow.bridge", W, "the workflow bridge file could not be updated")`
    - `("workflow.dismiss", E, "the workflow flag state could not be saved")`

---

## 4. Part M24a — Engine Behaviour (`am-engine`)

### 4.1 Own Module and State (`am-engine/src/workflow.rs`)

Per `architecture.md` §6, `Floor` holds `pub(crate) workflow: crate::workflow::WorkflowState` — no workflow fields directly on `Floor` or `Runtime`.

```rust
pub(crate) struct WorkflowState {
    pub app_json: PathBuf,
    pub folder: String,
    pub dismissed: bool,
    pub last_scan: Option<Instant>,
    pub status: WorkflowStatus,
    pub dirty_emit: bool,
}
```
Add `pub workflow_scan_every: Duration` (default `Duration::from_secs(5)`) to `EngineConfig` (`am-engine/src/api.rs`) so tests can run fast scans.

### 4.2 Root Scan and Flag (`scan_workflow`)

Called:
1. Once at `Floor::open` (before initial `emit_view(true)`).
2. Immediately after `workflow_save` and `workflow_dismiss_flag`.
3. On `EngineCommand::WorkflowStatus` and `EngineCommand::Refresh`.
4. Periodically in `Floor::tick` when `last_scan.is_none_or(|t| t.elapsed() >= cfg.workflow_scan_every)` (5 s default; single `read_dir` of the project root, no OS file watcher, never inspects `.agentmonitor/`).

Scan logic:
1. `std::fs::read_dir(root)` (root entries only, non-recursive, regular files / symlinks to files):
   - Find actual on-disk filename matching `is_agents_md_name`, `is_claude_md_name`, `is_gemini_md_name` (case-insensitive, preserves exact on-disk casing).
2. Check `<root>/.claude/` (single directory check if `.claude` is a directory) for a file matching `is_claude_md_name` (`.claude/CLAUDE.md`).
3. Parent folder check: walk `let mut cur = root.parent();` up to drive root, checking file existence (names only, no content reads) for `CLAUDE.md` and `AGENTS.md`. Record the nearest `parent_claude_md` and nearest `parent_file` (any parent `CLAUDE.md` or `AGENTS.md`).
4. If root `CLAUDE.md` exists and `metadata.len() <= MAX_FILE_BYTES`, read it to compute `claude_imports_agents = has_agents_import(&text)`. Same for root `GEMINI.md` -> `gemini_imports_agents`.
5. Collect distinct canonical provider names of all non-archived agents on this floor (for `floor_reach`) and whether any non-archived agent uses `gemini` (`has_gemini_agent`).
6. Compute:
   - `has_any_file = agents_md.is_some() || claude_md.is_some() || dot_claude_md.is_some()`
   - `flagged = !has_any_file && !self.workflow.dismissed`
   - `primary_file`: prefer `agents_md`, else `claude_md`, else `dot_claude_md` (as `Option<WorkflowTarget>` and `Option<PathBuf>`).
   - `floor_reach = compute_reach(&floor_providers, &facts, GEMINI_IMPORT_VERIFIED)`.
   - `half_covered = is_half_covered(&facts, &floor_reach)`.
7. If `new_status != self.workflow.status` (or `force`), update `self.workflow.status` and emit `EngineEvent::Workflow(WorkflowEvent::Status(status))` (and `FloorView.workflow` updates on the next `emit_view(false)`).

### 4.3 Per-Folder Dismiss (`workflow_dismiss_flag`)

- Uses the exact `app.json` lock pattern from `approval.rs:708-735`:
  ```rust
  let saved = {
      let _app_json = am_core::appstate::lock_app_json();
      let mut st = am_core::appstate::AppState::load(&app_json).unwrap_or_default();
      st.set_workflow_flag_dismissed(&folder, dismissed);
      st.save(&app_json)
  };
  ```
- **Critical engine fix (`am-engine/src/engine.rs:100-122`, `TabStore::save`):**
  - Read back `self.state.workflow_flag_dismissed = disk.workflow_flag_dismissed;` in `TabStore::save` (right next to `automation_approval`, `secret_names`, `late_grace_secs`), so saving tabs never overwrites dismissed workflow flags with a stale start-time copy!
- On error: `self.fault("workflow.dismiss", None, ...)`.
- On success: update `self.workflow.dismissed`, log `EventKind::Workflow` `{ "action": if dismissed { "dismiss" } else { "show" } }`, run `scan_workflow(true)`.

### 4.4 Open (`workflow_open`)

On `EngineCommand::WorkflowOpen { target }`:
1. Resolve target path inside `self.layout.project()` (using the actual on-disk casing found by scan, or canonical `AGENTS.md` / `CLAUDE.md` / `.claude/CLAUDE.md` if missing).
2. Run a fresh scan first so reach, bridge preview, and running-agent count are current.
3. Compute:
   - `running_agents`: count of non-archived, non-assist (`!rec.is_assist()`) agents where `rt.alive()` is true.
   - `claude_bridge`: `plan_bridge("CLAUDE.md", existing_claude_md.as_deref(), default_eol)` (when `target == AgentsMd`).
   - `gemini_bridge`: `Some(plan_bridge("GEMINI.md", ...))` ONLY when `target == AgentsMd && has_gemini_agent && GEMINI_IMPORT_VERIFIED`.
4. If target file does not exist -> emit `WorkflowEvent::Opened(WorkflowOpenResult::Missing { target, path, running_agents, claude_bridge, gemini_bridge, status })`.
5. Check `metadata.len() > MAX_FILE_BYTES` -> `self.fault("workflow.open", None, ...)` + emit `WorkflowEvent::Opened(WorkflowOpenResult::Refused { target, path, reason })`.
6. Read raw bytes (`std::fs::read(&path)`). If I/O error -> fault `workflow.open` + `Refused`.
7. Validate UTF-8 (`String::from_utf8(bytes)`). If invalid UTF-8 -> fault `workflow.open` + `Refused` (`"File is not valid UTF-8 and cannot be edited here."`).
8. Compute SHA-256 hex digest (`sha2::Sha256`, already in `am-engine/Cargo.toml`) -> `hash: String`, and file `mtime` -> `modified_iso: Option<String>`.
9. Parse `doc = am_core::workflow::parse(&text)`.
10. Emit `WorkflowEvent::Opened(WorkflowOpenResult::Loaded(Box::new(WorkflowLoaded { target, path, hash, modified_iso, raw_text: text, doc, running_agents, claude_bridge, gemini_bridge, status })))`.

### 4.5 Save (`workflow_save`)

On `EngineCommand::WorkflowSave(req)`:
1. Resolve exact on-disk path for `req.target` inside `self.layout.project()`.
2. **Conflict check (before writing a single byte):**
   - Check if `path` exists on disk now:
     - If `req.expect_hash` is `None` (creator saving a brand-new file) AND `path.exists()` -> read current file (up to `MAX_FILE_BYTES`), compute `disk_hash`, emit `WorkflowEvent::SaveConflict(WorkflowConflict { ... })`, return without writing.
     - If `req.expect_hash` is `Some(expected)`:
       - If `!path.exists()` -> emit `SaveConflict` (with `disk_hash: None`, `disk_text: None`), return without writing.
       - Read disk bytes, compute `disk_hash`. If `disk_hash != expected` -> emit `SaveConflict` (with `disk_hash`, `disk_modified`, `disk_text`), return without writing.
3. Render authoritatively in engine via `let rendered = am_core::workflow::render(&req.doc);`.
4. Check `rendered.len() as u64 <= MAX_FILE_BYTES`.
5. Atomic write via `am_core::fsutil::atomic_write(&path, rendered.as_bytes())`.
   - On error (e.g. read-only folder, locked file): `self.fault("workflow.save", None, ...)` + emit `WorkflowEvent::SaveFailed { target: req.target, reason }`, return.
6. Compute `new_hash = sha256_hex(rendered.as_bytes())`.
7. **Bridges (only when `req.target == WorkflowTarget::AgentsMd`):**
   - **Claude bridge (`req.write_claude_bridge`, D4):**
     - Read ONLY `<project>/CLAUDE.md` (actual on-disk casing if present, never any parent folder!).
     - `let plan = am_core::workflow::plan_bridge("CLAUDE.md", existing.as_deref(), req.doc.eol);`
     - If `let Some(text) = plan.new_text`: write `<project>/CLAUDE.md` via `fsutil::atomic_write`. On error, `self.fault("workflow.bridge", None, ...)` and record `bridge_warning`.
   - **Gemini bridge (`req.write_gemini_bridge && has_gemini_agent && GEMINI_IMPORT_VERIFIED`, D11):**
     - Same atomic write for `<project>/GEMINI.md` only.
8. **Queued re-read note to running agents (`req.notify_running`, D5, G6):**
   - Collect all non-archived, non-assist (`!rec.is_assist()`) agents with `rt.alive() == true`.
   - Note text: `format!("The workflow file {} changed. Re-read it before your next step.", path.display())`.
   - Enqueue on each running agent's queue via `rt.queue.add_forced(QueueItem::prompt(QueueSource::App, note_text), false)` (appended to the end of open items, `Delivery::Idle` — delivered when idle through Feature 12, visible on the Queue tab, survives restart, allowed past `ConstrainFilter`, respects user/limit/budget/cancel pauses, never forces a restart, and does NOT trigger `wake_prompt`'s "Reply by writing a JSON file into outbox/"). Mark `self.qdirty.insert(id)`.
9. Log `EventKind::Workflow` `{ "action": "save", "target": ..., "path": ..., "claudeBridge": ..., "geminiBridge": ..., "notified": notified_count }`.
10. Run `self.scan_workflow(true)` immediately so flag, reach, and `FloorView` update.
11. Emit `WorkflowEvent::Saved(WorkflowSaveResult { target, path, hash: new_hash, claude_bridge_action, gemini_bridge_action, bridge_warning, notified_agents })`.

### 4.6 Start-Brief Fallback Line for Every Provider (`protocol.rs`, `session.rs`, `spawner.rs`, `clear.rs`)

Add `pub(crate) fn primary_workflow_path(&self) -> Option<PathBuf>` on `Floor` (returns `<root>/AGENTS.md` if present, else `<root>/CLAUDE.md`, else `<root>/.claude/CLAUDE.md`, else `None`).
- Update `protocol::start_prompt(layout, agent, workflow_file: Option<&Path>) -> String`:
  - When `Some(wf)`, append: `" Project rules: {}. Read it first."` (using `wf.display()`).
- Update `protocol::temp_prompt(layout, agent, objective, parent, isolated, workflow_file: Option<&Path>) -> String`:
  - When `Some(wf)`, insert `"Project rules: {}. Read it first.\n"` right after the `[TEMP JOB]` header line (works even when `isolated == true` puts the temp in a git worktree outside the project root!).
- Pass `self.primary_workflow_path().as_deref()` at all three call sites:
  - `am-engine/src/session.rs:371` (`start_session_now`)
  - `am-engine/src/clear.rs:242` (`finish_clear` restart branch)
  - `am-engine/src/spawner.rs:268` (`start_temp_with` default prompt — meeting assistant uses its own custom `prompt` closure and is untouched)
- Also update `queue.rs` where `start_prompt` is called after an injected `/clear` (verify exact call site in `runtime.rs` / `queue.rs` during `M24a-B05`).

### 4.7 Exact `EngineCommand`, `EngineEvent`, and `FloorView` Shapes

Put the new types in `app/crates/am-engine/src/api/workflow.rs` and `pub use workflow::*;` in `am-engine/src/api.rs` (matching `api/assist.rs`, `api/media.rs`).

**`EngineCommand` variants (`am-engine/src/api.rs`):**
```rust
/// M24a: project workflow file (AGENTS.md / CLAUDE.md).
WorkflowStatus,
WorkflowDismissFlag { dismissed: bool },
WorkflowOpen { target: am_core::workflow::WorkflowTarget },
WorkflowSave(Box<WorkflowSaveRequest>),
```

**`EngineEvent` variant (`am-engine/src/api.rs`):**
```rust
/// M24a: workflow file status, open, save, conflict, or save error.
Workflow(WorkflowEvent),
```

**`FloorView` addition (`am-engine/src/api.rs:1007`):**
```rust
/// M24a: compact workflow flag and reach summary (drives background tab marks and floor header).
#[serde(default)]
pub workflow: WorkflowSummary,
```

**Types in `am-engine/src/api/workflow.rs`:**
- `WorkflowSummary`: `flagged: bool`, `dismissed: bool`, `has_any_file: bool`, `primary_target: Option<WorkflowTarget>`, `primary_name: Option<String>`, `parent_file: Option<PathBuf>`, `half_covered: bool`, `reach: Vec<ProviderReach>`.
- `WorkflowStatus`: `summary: WorkflowSummary`, `files: Vec<WorkflowFileEntry>` (`target`, `name`, `path`), `has_gemini_agent: bool`, `gemini_import_verified: bool`.
- `WorkflowSaveRequest`: `target: WorkflowTarget`, `doc: WorkflowDoc`, `expect_hash: Option<String>`, `write_claude_bridge: bool`, `write_gemini_bridge: bool`, `notify_running: bool`.
- `WorkflowOpenResult`: `Loaded(Box<WorkflowLoaded>)` | `Missing { target, path, running_agents, claude_bridge, gemini_bridge, status }` | `Refused { target, path, reason }`.
- `WorkflowLoaded`: `target`, `path`, `hash`, `modified_iso`, `raw_text`, `doc`, `running_agents`, `claude_bridge`, `gemini_bridge`, `status`.
- `WorkflowSaveResult`: `target`, `path`, `hash`, `claude_bridge: Option<BridgeAction>`, `gemini_bridge: Option<BridgeAction>`, `bridge_warning: Option<String>`, `notified_agents: usize`.
- `WorkflowConflict`: `target`, `path`, `disk_hash: Option<String>`, `disk_modified: Option<String>`, `disk_text: Option<String>`.
- `WorkflowEvent`: `Status(WorkflowStatus)` | `Opened(WorkflowOpenResult)` | `Saved(WorkflowSaveResult)` | `SaveConflict(WorkflowConflict)` | `SaveFailed { target: WorkflowTarget, reason: String }`.

---

## 5. Part M24a — Desktop UI (`am-app`)

### 5.1 Architecture Boundary

Per `architecture.md` §1 & §8:
- `am-app` **never** reads or writes project workflow files itself (all file I/O goes through `EngineCommand::WorkflowOpen` / `WorkflowSave` / `WorkflowDismissFlag`).
- `screens/workflow.rs` imports **only** `crate::app`, `crate::workflow`, `crate::model`, `crate::theme`, `crate::ui`, `crate::screens::md` — never `am_core` or `am_engine`.
- `am-app/src/workflow.rs` holds `WorkflowUi` state, `WorkflowMsg`, and calls **pure** `am_core::workflow::{render, diff_hunks, default_template, empty_template, can_convert_to_list, list_to_description, plan_bridge, has_placeholder}` (zero I/O!) so live Preview and Save Review diff stay 100% in sync with the engine.
- `am-app/src/workflow_map.rs` converts `am_engine::WorkflowEvent` / `WorkflowSummary` <-> UI types (same pattern as `chat_map.rs` and `activity_map.rs`).
- Opening the file in the user's external editor uses `open::that(&path)` (already in `am-app/Cargo.toml:29`).

### 5.2 Flag Mark and Floor Banner (`workflow-flag-m24.html`)

- **Tab bar (`am-app/src/screens/tabs.rs`):**
  - When `tab.ready && tab.snap.workflow.flagged`: draw a small muted-warn dot/mark (per `workflow-flag-m24.html`) in `badges()` **after** the M23.6 `working`/`idle` pill and **outside** `combine_notifications` (never counted in failed/ask/unread).
  - Add `"No CLAUDE.md or AGENTS.md in this folder"` line to `tab_tooltip()` when `flagged`.
  - Keep `TAB_W = 214.0` and adjust `tab_title_max_chars` when `flagged` so the pinned `✕` close button never clips, even with 20 tabs.
- **Floor header & banner (`am-app/src/screens/floor.rs`):**
  - **No file, not dismissed:** responsive wrapping banner above the agent table:
    - Line 1: `"No CLAUDE.md or AGENTS.md in this folder. Agents start without project rules."` + **Create workflow** (`Btn::Primary`) + **Dismiss** (`Btn::Ghost`).
    - Line 2 (only when `parent_file.is_some()`): `"A parent folder's file also applies: <path>"`.
  - **No file, dismissed:** no tab mark, no banner. Quiet `"Workflow: none · Create"` button in the floor header + `"Show workflow flag again"` action in the floor header `⋯` menu.
  - **File exists, OK:** quiet `"Workflow: <name>"` button in the floor header (opens `Screen::Workflow`).
  - **File exists, half-covered (e.g. `CLAUDE.md` only while floor has an `agy`/`codex` agent):** quiet inline reach strip `"Read by: Claude ✓ · agy ✗"` + **Fix / Edit** button.
  - Never shown on the Welcome screen (`screens/welcome.rs`).

### 5.3 Creator and Editor Screen (`Screen::Workflow`, `workflow-creator-m24.html`, `workflow-editor-m24.html`)

- Add `Screen::Workflow` (`app/state.rs:6`) and a sidebar item `"Workflow"` under Floor (below `"Plan"`, with a subtle dot when `flagged`, OQ1).
- Per-floor UI state `pub workflow_ui: HashMap<FloorId, crate::workflow::WorkflowUi>` on `App` (preserves unsaved edits across tab switches, same pattern as `activity_ui`).
- **Top bar:**
  - File switcher chips when multiple files exist (`AGENTS.md`, `CLAUDE.md`, `.claude/CLAUDE.md`) or fixed `AGENTS.md` badge when creating a new file.
  - Segmented **Edit** | **Preview** mode switch.
  - Action buttons: **Open in editor** (disabled until file exists), **Reload** (when editing existing file), **Cancel**, **Review and save** (`Btn::Primary`, enabled when creating or when dirty and not in conflict).
- **Creator start choice (when no file exists yet):**
  - Centered choice card: **From template** (loads `default_template(folder_name, default_eol)`) and **Empty** (loads `empty_template(folder_name, default_eol)`).
- **Edit view (split pane):**
  - **Left column (section list):** Intro/Title entry + all `##` sections with up/down reorder buttons, remove (`×`), dirty indicator dot (`●`), and **+ Section** button at the bottom.
  - **Right column (selected section):**
    - **Title** `text_input` (hidden for `level == 0` preamble Intro; editable for `level == 1` and `level == 2`, keeping level intact).
    - Content mode segmented switch: **List** | **Description**.
      - Switching `List -> Description` joins items via `list_to_description` and marks section dirty.
      - Switching `Description -> List` is enabled iff `can_convert_to_list(&text).is_some()`; otherwise disabled with tooltip `"Text has more than list items"`.
    - **List mode:** **Bullets** (`- ` / `* `) | **Numbered** (`1. `) segmented toggle; one `text_input` per item with `↑`, `↓`, `×`, and **+ Add item** button.
    - **Description mode:** mono `text_editor` (`text_editor::Content` synced per selected section, as in `ProvUi`). When `kept_verbatim == true`, show `"Kept as written"` chip with tooltip `"This section has content the editor does not model (table, code, sub-headings, nested lists). It is saved exactly as you leave it."`
    - Placeholder highlight note when `has_placeholder` is true on a template section.
    - Empty-section warning when a section has no content: `"Section has no content; it will be saved as a heading only."`
- **Preview view:**
  - Renders `am_core::workflow::render(&doc)` via `screens/md.rs` inside a scrollable pane (tables render as raw lines in `md.rs`, as noted in review §2).
- **Refused / Conflict states:**
  - Refused (>1 MB or non-UTF-8): inline error card with reason + **Open in editor**.
  - Conflict (`SaveConflict`): warning banner `"<file> changed on disk at <time> since you opened it. Saving is off."` + **Reload (lose edits)** + **Compare** (shows line diff between disk text and local rendered text).

### 5.4 Save Review Modal (`Modal::WorkflowSaveReview`)

- Shows target file path and:
  - For a new file: full rendered preview text in mono scrollable box.
  - For an existing file: line diff hunks (`diff_hunks(&raw_text, &rendered, 3)`) with green `+` / red `-` styling (only changed sections shown).
- **Claude bridge tick box** (shown when saving `AGENTS.md` and `claude_bridge.action != AlreadyPresent`; default **checked**, D4):
  - `"Add @AGENTS.md to CLAUDE.md so Claude agents read it"` + caption (`"creates CLAUDE.md"` or `"adds 1 line at the top of CLAUDE.md"`).
- **Gemini bridge tick box** (shown ONLY when saving `AGENTS.md`, `has_gemini_agent`, `gemini_import_verified`, and `action != AlreadyPresent`; default checked, D11):
  - `"Add @AGENTS.md to GEMINI.md"`.
- **Reach table (D7):** `"Read by:"` row showing each provider on this floor with `✓` / `✗` / `?` computed **as it will be after this save** (dynamically updates when the bridge tick box is toggled!).
- **Running agents tick box** (shown when `running_agents > 0`; default **checked**, D5):
  - `"Tell the N running agents to re-read it"` (subtext: `"Queued note when idle; no restart."` + spike S01a note if relevant).
- Footer: **Back** and **Save** (`Btn::Primary`). On `Saved`, close modal and show success toast (`"Saved AGENTS.md · told N running agents"`). On `SaveFailed`, show inline danger error (e.g. read-only folder).

### 5.5 FakeBackend Parity (`am-app/src/fake_workflow.rs`)

Add `am-app/src/fake_workflow.rs` handling `WorkflowStatus`, `WorkflowDismissFlag`, `WorkflowOpen`, and `WorkflowSave` in memory (including simulated conflict, read-only error, bridge preview, and running-agent count) so `AM_DEMO=1` and headless UI tests exercise every state without touching disk.

---

## 6. Part M24a — Disjoint File Ownership and Parallel Schedule

Backend owns ONLY `am-core/**`, `am-engine/**`, and `app/docs/research-subscriptions.md`. Frontend owns ONLY `am-app/**`. Zero files overlap.

| Owner | Owned files (exact) |
|---|---|
| **Backend (`am-core`, `am-engine`)** | `app/docs/research-subscriptions.md` (append §7)<br>`app/crates/am-core/src/workflow.rs` (new)<br>`app/crates/am-core/tests/fixtures/example_claude.md` (new — exact byte copy of user's example)<br>`app/crates/am-core/src/lib.rs` (declare `pub mod workflow`)<br>`app/crates/am-core/src/appstate.rs` (`workflow_flag_dismissed`)<br>`app/crates/am-core/src/eventlog.rs` (`EventKind::Workflow`)<br>`app/crates/am-core/src/errcode.rs` (`workflow.*` codes)<br>`app/crates/am-engine/src/workflow.rs` (new)<br>`app/crates/am-engine/src/api/workflow.rs` (new)<br>`app/crates/am-engine/src/api.rs` (command/event/config/FloorView wiring)<br>`app/crates/am-engine/src/lib.rs` (declare `mod workflow`)<br>`app/crates/am-engine/src/engine.rs` (`TabStore::save` keeps `workflow_flag_dismissed`)<br>`app/crates/am-engine/src/floor.rs` (minimal: hold `workflow: WorkflowState`, call `scan_workflow`, wire `handle` arms, `FloorView.workflow`)<br>`app/crates/am-engine/src/activity.rs` (one `EventKind::Workflow => Tap::NotShown` arm)<br>`app/crates/am-engine/src/protocol.rs` (optional `workflow_file` line in `start_prompt` / `temp_prompt`)<br>`app/crates/am-engine/src/session.rs`, `clear.rs`, `spawner.rs` (pass `primary_workflow_path()`)<br>`app/crates/am-engine/tests/workflow_flow.rs` (new) |
| **Frontend (`am-app`)** | `app/crates/am-app/src/workflow.rs` (new — `WorkflowUi`, `WorkflowMsg`, pure core helpers)<br>`app/crates/am-app/src/workflow_map.rs` (new — engine <-> UI mapping)<br>`app/crates/am-app/src/screens/workflow.rs` (new — creator, editor, preview, save review, conflict compare)<br>`app/crates/am-app/src/screens/mod.rs` (declare `pub mod workflow`)<br>`app/crates/am-app/src/screens/tabs.rs` (tab flag mark + tooltip)<br>`app/crates/am-app/src/screens/floor.rs` (flag banner, dismissed chip, `⋯` show-again, half-covered reach)<br>`app/crates/am-app/src/app/update/workflow.rs` (new — `update_workflow` + event handlers)<br>`app/crates/am-app/src/app/update/mod.rs` (declare `mod workflow`)<br>`app/crates/am-app/src/app/update/tick.rs` (dispatch `EngineEvent::Workflow`)<br>`app/crates/am-app/src/app/state.rs` (`Screen::Workflow`, `Modal::WorkflowSaveReview`, `Message::Workflow`, `App.workflow_ui`)<br>`app/crates/am-app/src/app/view.rs` (sidebar item, content arm, modal arm)<br>`app/crates/am-app/src/app.rs` (minimal: wire `update_workflow` dispatch)<br>`app/crates/am-app/src/model.rs` (`FloorSnapshot.workflow`)<br>`app/crates/am-app/src/bridge.rs` (`EngineEvent::Workflow`)<br>`app/crates/am-app/src/engine_backend.rs` (map `EngineEvent::Workflow` + `FloorView.workflow`)<br>`app/crates/am-app/src/fake.rs`, `fake/backend.rs`, `fake/seed.rs`, `fake_workflow.rs` (new), `fake/tests.rs` |

**Parallel execution schedule (single uncommitted tree, separate `CARGO_TARGET_DIR`):**
1. **Stage 1:** Backend runs `M24a-S01` (spikes -> `research-subscriptions.md`), then lands `M24a-B01` (`am-core/src/workflow.rs`, `appstate.rs`, `eventlog.rs`, `errcode.rs`) and `M24a-B02` (`am-engine/src/api/workflow.rs` + `api.rs` shapes) and verifies `cargo check -p am-engine` passes. Backend tells lead; lead tells Frontend.
2. **Stage 2 (parallel):**
   - Backend completes `M24a-B03`..`M24a-B06` (`CARGO_TARGET_DIR=app\target-m24a-be`, `cargo test -p am-core -p am-engine`).
   - Frontend builds `M24a-F01`..`M24a-F05` (`CARGO_TARGET_DIR=app\target-m24a-fe`, `cargo test -p am-app`).
3. **Stage 3:** Tester (`M24a-T01`..`M24a-T03`) -> Reviewer (`M24a-R01`) -> Installer build (`app\scripts\package.ps1`).

---

## 7. Part M24a — Tasks per Owner

### Spike (Backend)
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M24a-S01** | BE | Run CLI probes in scratch folders under `%TEMP%` (delete after): (a) Claude Code 2.1.352 `--resume` and `/clear` re-read of `CLAUDE.md`/`@AGENTS.md`; (b) Gemini CLI 0.71.1 `@AGENTS.md` import inside `GEMINI.md`; (c) Cursor `cursor-agent` availability/probe. Append §7 (with G1 + G2 + S01 tables and `[V]`/`[I]`/`[U]` labels) to `app/docs/research-subscriptions.md`. | M24a.0a, M24a.0b, M24a.0c |

### Backend Tasks (`am-core`, `am-engine`)
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M24a-B01** | BE | `am-core/src/workflow.rs` + `appstate.rs` + `eventlog.rs` + `errcode.rs`: file name matchers, `WorkflowDoc` / `Section` / `parse` / `render` (Intro + `#`/`##` outside fences, flat List vs Description, `kept_verbatim`, byte-exact round-trip incl. CRLF/LF/mixed/BOM/trailing newline, rename-only splice), `default_template` / `empty_template`, `diff_hunks`, `plan_bridge`, `compute_reach`, `AppState.workflow_flag_dismissed`, `EventKind::Workflow`, `workflow.*` error codes. Copy user's example file into `am-core/tests/fixtures/example_claude.md` and unit-test byte-exact round-trip + all fixtures. | M24a.1a, M24a.2a, M24a.2b, M24a.2c, M24a.2d, M24a.3c, M24a.3f |
| **M24a-B02** | BE | API shapes (`am-engine/src/api/workflow.rs`, `api.rs`, `activity.rs`): `EngineCommand::{WorkflowStatus, WorkflowDismissFlag, WorkflowOpen, WorkflowSave}`, `EngineEvent::Workflow(WorkflowEvent)`, `FloorView.workflow: WorkflowSummary`, `EngineConfig.workflow_scan_every`, `EventKind::Workflow => Tap::NotShown`. Verify `cargo check -p am-engine` passes so Frontend can start. | All M24a |
| **M24a-B03** | BE | Engine scan & dismiss (`am-engine/src/workflow.rs`, `floor.rs`, `engine.rs`): `WorkflowState`, root `read_dir` scan (case-insensitive `CLAUDE.md`, `AGENTS.md`, `.claude/CLAUDE.md`), parent folder name scan, `floor_reach` & `half_covered`, 5 s periodic scan in `Floor::tick`, `workflow_dismiss_flag` persisted in `app.json` via `lock_app_json()`, preserve `workflow_flag_dismissed` in `TabStore::save`. | M24a.1a, M24a.1b, M24a.1c, M24a.1d, M24a.3f |
| **M24a-B04** | BE | Engine open & save (`am-engine/src/workflow.rs`): `workflow_open` (1 MB cap, UTF-8 check, SHA-256 hash, mtime, bridge previews, running-agent count); `workflow_save` (hash conflict check -> `SaveConflict`, authoritative `render`, `fsutil::atomic_write`, local-only `CLAUDE.md` `@AGENTS.md` bridge + conditional `GEMINI.md` bridge, queued `QueueItem::prompt(QueueSource::App, ...)` re-read note to running non-assist agents, `EventKind::Workflow` logging, immediate rescan). | M24a.3a, M24a.3b, M24a.3c, M24a.3d, M24a.3e |
| **M24a-B05** | BE | Start-brief fallback line (`protocol.rs`, `session.rs`, `clear.rs`, `spawner.rs`, `queue.rs` post-clear brief if applicable): add `Project rules: <path>. Read it first.` to `start_prompt` and `temp_prompt` when `Floor::primary_workflow_path()` is `Some` (every provider, including custom and isolated worktree temps; meeting assistant untouched). | M24a.3e |
| **M24a-B06** | BE | Engine integration test suite (`am-engine/tests/workflow_flow.rs`): root scan, case-insensitive names, `.claude/CLAUDE.md`, parent folder notice, dismiss survives restart and `TabStore::save`, open >1 MB & non-UTF-8 refused, save creates `AGENTS.md` + local `CLAUDE.md` bridge (never touches parent `CLAUDE.md`), hash conflict refuses save without overwrite, queued re-read note reaches running agent (skips stopped/archived/assist), start brief includes workflow path for every provider. | M24a.1a–e, M24a.3a–f |

### Frontend Tasks (`am-app`)
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M24a-F01** | FE | Bridge, model, and FakeBackend (`model.rs`, `bridge.rs`, `workflow.rs`, `workflow_map.rs`, `engine_backend.rs`, `fake_workflow.rs`, `fake/backend.rs`, `fake/seed.rs`, `app/update/workflow.rs`, `app/update/tick.rs`): wire `FloorSnapshot.workflow`, `EngineEvent::Workflow`, `WorkflowUi` per floor, `WorkflowMsg`, and full `FakeBackend` workflow simulation (incl. conflict & read-only states). | All M24a UI |
| **M24a-F02** | FE | Flag UI (`screens/tabs.rs`, `screens/floor.rs`): tab bar flag mark after M23.6 status pill and outside `combine_notifications` + tooltip; floor banner (missing file + parent line + Create/Dismiss), dismissed quiet header chip + `⋯` "Show again", half-covered "Read by" strip; absent on Welcome screen. Matches `workflow-flag-m24.html`. | M24a.1b, M24a.1c, M24a.1d, M24a.1e, M24a.3f |
| **M24a-F03** | FE | Creator & Editor screen (`Screen::Workflow`, `screens/workflow.rs`, `app/view.rs`, `app/state.rs`): sidebar entry, file switcher (`AGENTS.md`/`CLAUDE.md`/`.claude/CLAUDE.md`), From template / Empty start choice, left section list (reorder, add, remove, dirty dot), Edit/Preview tabs (`screens/md.rs`), List vs Description controls (Bullets/Numbered, disabled List tooltip, "Kept as written" chip, placeholder highlight, empty-section warning), Open in editor (`open::that`), Refused & Conflict banners + Compare diff view. Matches `workflow-creator-m24.html` & `workflow-editor-m24.html`. | M24a.2c, M24a.2d, M24a.2e, M24a.2f |
| **M24a-F04** | FE | Save review modal (`Modal::WorkflowSaveReview`, `screens/workflow.rs`): new-file text or changed-section line diff, `CLAUDE.md` bridge tick box (default on) with create/prepend caption, conditional `GEMINI.md` bridge tick box, dynamic "Read by" reach table, running-agents re-read tick box (default on), Save toast & error display. | M24a.3a, M24a.3c, M24a.3d, M24a.3f |
| **M24a-F05** | FE | Frontend unit & FakeBackend tests (`am-app`): flag visibility/dismiss/show-again, tab badge non-collision with M23.6 & M17, creator template & empty flows, List ↔ Description conversion guards, dirty tracking, conflict reload & compare, save review bridge toggle updating "Read by", read-only error state. | M24a.1b–e, M24a.2d–f, M24a.3a–f |

### Verification Tasks (Tester & Reviewer)
| ID | Owner | Task | Criteria |
|---|---|---|---|
| **M24a-T01** | TST | Automated suite: `cargo test -p am-core`, `cargo test -p am-engine -- --test-threads=1`, `cargo test -p am-app`, workspace clippy (`-D warnings`) and `--no-default-features` check. | All automated |
| **M24a-T02** | TST | Real-file & real-CLI verification: open and save the exact example `CLAUDE.md` with zero edits (confirm SHA-256 identical); save a new `AGENTS.md` in a folder under `D:\Koding` (confirm `CLAUDE.md` `@AGENTS.md` created, parent `D:\Koding\CLAUDE.md` untouched, Claude & agy agents both see the codeword; running agent receives queued re-read note). | M24a.2b, M24a.3c, M24a.3d, M24a.3e |
| **M24a-T03** | TST | Real-app screenshots of `workflow-flag` (missing, parent line, dismissed, half-covered, crowded 20-tab bar), `workflow-creator`, `workflow-editor` (example file split, Kept chip, conflict), and `Save review` modal in dark and light themes. Write `app/docs/test-report-m24a.md`. | M24a.1e, M24a.2e–f, M24a.3f |
| **M24a-R01** | REV | Code review against `plan-m24.md`, `architecture.md`, and acceptance criteria -> `app/docs/review-m24a.md`. | All M24a |

---

## 8. Part M24a — Acceptance Criteria and Test Matrix

### Acceptance Criteria

| Code | Criterion | How verified |
|---|---|---|
| **M24a.0a** | Claude Code `--resume` and `/clear` re-read behavior for `CLAUDE.md`/`@AGENTS.md` is probed and documented in `research-subscriptions.md` §7 with `[V]` evidence. | `M24a-S01` doc check |
| **M24a.0b** | Gemini CLI `@AGENTS.md` import inside `GEMINI.md` is probed and documented in `research-subscriptions.md` §7; `GEMINI.md` bridge is enabled only if verified `[V]` and floor has a Gemini agent. | `M24a-S01` + unit/flow test |
| **M24a.0c** | Cursor CLI availability is checked and documented (`[V]` if installed, `[U]` if not installed); G1 & G2 probe tables are recorded in `research-subscriptions.md` §7. | `M24a-S01` doc check |
| **M24a.1a** | Root scan matches fixed names case-insensitively (`CLAUDE.md`, `AGENTS.md`, `.claude/CLAUDE.md`) with zero AI and zero `regex` crate; `.agentmonitor/`, `GEMINI.md`, and `CLAUDE.local.md` do not silence the flag. | Unit (`am-core`) + flow (`workflow_flow.rs`) |
| **M24a.1b** | Missing-workflow flag shows on the tab bar (after M23.6 status pill, outside M17 combined badge, no clip of `✕`) and as a one-line banner in the floor header; never on the Welcome screen. | `am-app` tests + **screenshot** |
| **M24a.1c** | If a parent folder up to drive root has `CLAUDE.md` or `AGENTS.md`, the folder is still flagged and the banner adds `"A parent folder's file also applies: <path>"`. | Flow test + `am-app` test |
| **M24a.1d** | Dismissing the flag hides tab mark and banner, leaves a quiet `"Workflow: none · Create"` + `"Show again"` option, persists per folder in `app.json` (never in project folder), and survives restart and `TabStore::save`. | Unit (`appstate.rs`) + flow test + `am-app` test |
| **M24a.1e** | Flag re-checks at floor open, immediately after save, and every ~5 s scan (creating or deleting `AGENTS.md` externally updates the UI automatically). | Flow test (`workflow_flow.rs`) |
| **M24a.2a** | Parser splits only at `# ` / `## ` lines at column 0 outside ` ``` ` / `~~~` fenced code blocks; `###`+ stays in body; text before the first heading is Intro; List mode triggers only for flat `- ` / `* ` / `1. ` lists (keeping marker kind); nested lists, tables, code fences, and sub-headings open as Description (`kept_verbatim: true`). | Unit tests (`am-core/workflow.rs`) |
| **M24a.2b** | Byte-for-byte round trip: `render(parse(f)) == f` on the exact 181-line user example `CLAUDE.md` (CRLF) AND on fixtures with LF, mixed endings, UTF-8 BOM, no final newline, `#` inside fences, setext headings, front matter, and tables. Editing one section leaves all other sections byte-identical; renaming a section keeps its heading level and body bytes. | Unit tests (`am-core/workflow.rs`) + real-file test (`M24a-T02`) |
| **M24a.2c** | Creator offers generic **From template** (no Agent Monitor specifics or provider/model names, placeholders in `<...>`) and **Empty**; supports adding, removing, reordering sections, List (Bullets/Numbered) rows, Description mono editor, List ↔ Description conversion (Description -> List disabled with tooltip when non-list text exists), and Preview (`screens/md.rs`). | Unit (`am-core`) + `am-app` tests + **screenshot** |
| **M24a.2d** | Editor supports choosing between `AGENTS.md`, `CLAUDE.md`, and `.claude/CLAUDE.md` when multiple exist, shows dirty dots, empty-section warning, `"Kept as written"` chip + tooltip, Reload, and Open in editor (`open::that`). | `am-app` tests + **screenshot** |
| **M24a.2e** | Opening a file larger than 1 MB or containing invalid UTF-8 is refused cleanly with a clear reason and never corrupts the file. | Flow test (`workflow_flow.rs`) + `am-app` test |
| **M24a.2f** | `am-app` performs zero workflow file reads/writes; `screens/workflow.rs` imports neither `am_core` nor `am_engine`. | Code review (`M24a-R01`) |
| **M24a.3a** | Save checks on-disk SHA-256 against `expect_hash` (and checks non-existence for brand-new files); mismatch emits `SaveConflict` and writes zero bytes, offering Reload and Compare diff. | Flow test + `am-app` test |
| **M24a.3b** | Save writes atomically via `am_core::fsutil::atomic_write`; write failures (e.g. read-only folder) emit `SaveFailed` + `workflow.save` fault without partial files. | Flow test + `am-app` test |
| **M24a.3c** | Saving `AGENTS.md` with the Claude bridge tick box on (default on) creates `<root>/CLAUDE.md` with `@AGENTS.md` or prepends `@AGENTS.md` to existing `<root>/CLAUDE.md` (preserving BOM & EOL, no-op if already present), shown in Save Review. Never edits any parent folder's file. | Unit (`am-core`) + flow test + real-CLI test (`M24a-T02`) |
| **M24a.3d** | Saving with "Tell running agents" on (default on) queues a `QueueSource::App` re-read prompt (`Delivery::Idle`) for each running non-archived, non-assist agent without restarting them; respects paused queues. | Flow test (`workflow_flow.rs`) |
| **M24a.3e** | Every provider's fresh start brief (`start_prompt`, `temp_prompt`) names the project's root workflow file (`Project rules: <path>. Read it first.`) when one exists; works for custom providers and worktree temps; meeting assistant unaffected. | Unit (`protocol.rs`) + flow test (`workflow_flow.rs`) |
| **M24a.3f** | "Read by: Claude ✓ · agy ✗ · ..." reflects exact provider rules (G1/G2), updates dynamically with bridge toggle in Save Review, and surfaces half-covered folders on the floor header. | Unit (`am-core`) + `am-app` tests + **screenshot** |

### Test Matrix

| Kind | Where | What it proves |
|---|---|---|
| **Unit (`am-core`)** | `am-core/src/workflow.rs`, `appstate.rs`, `errcode.rs` | Name matchers, parse/render round-trip on `fixtures/example_claude.md` (exact byte equality!) + CRLF/LF/mixed/BOM/no-EOF/fences/setext/front-matter/tables fixtures, rename-only splice, single-section edit leaving others untouched, flat List vs Description (`kept_verbatim`), `can_convert_to_list`, `default_template`, `diff_hunks`, `plan_bridge` (create/prepend/already-present/BOM), `compute_reach` (all 8 providers + parent `CLAUDE.md` trap), `AppState.workflow_flag_dismissed` serde. |
| **Flow (`am-engine`)** | `am-engine/tests/workflow_flow.rs` (`--test-threads=1`) | Root scan (missing, `AGENTS.md`, `claude.md`, `.claude/CLAUDE.md`, parent folder, external add/delete on tick), dismiss persistence across `TabStore::save`, open >1 MB & non-UTF-8 refusal, save atomic write + `CLAUDE.md` bridge (never parent), conflict hash refusal, queued re-read note to running agents only (not stopped/archived/assist), start brief line across providers & isolated temps, `error_codes_tests` all `workflow.*` codes live. |
| **UI (`am-app`)** | `am-app` unit & `FakeBackend` tests | Tab flag placement (non-collision with M23.6 & M17, `✕` unclipped), floor banner / parent line / dismiss / show-again / half-covered strip, creator template & empty, List ↔ Description guards, conflict Reload & Compare, Save Review diff + bridge toggle updating "Read by" + read-only failure. |
| **Real CLI & File** | `M24a-S01`, `M24a-T02` | Claude resume/clear probe, Gemini `@` import probe, Cursor check; open/save exact `CLAUDE.md` example (SHA-256 unchanged); new `AGENTS.md` + local `CLAUDE.md` bridge under `D:\Koding` reached by both Claude and agy while `D:\Koding\CLAUDE.md` stays untouched. |
| **Screenshots** | `M24a-T03` | Dark & light themes: flag banner + 20-tab bar, creator, editor (example split + Kept chip + conflict), Save Review modal. |

---

## 9. Part M24b — Folder in Its Own Window (Outline — To Be Detailed Later)

> **Status: OUTLINE ONLY.** Do not start M24b implementation from this section alone. Write a full detailed plan (`app/docs/plan-m24b.md` or expand this section) after M24a is complete and before M24b code begins.

### 9.1 Verified Code Constraints (G3, G8)

Direct source inspection confirms why M24b must be a two-step build:
- **Single-window view state (`am-app/src/app/state.rs:695-770`, `app.rs:396-433`):** `App` swaps one active tab into `app.floor` (104 uses in 29 files), `modal` (60/12), `screen` (38/13), `active` (38/9), `selected` (22/9), `detail_tab` (10/6).
- **Terminal snapshot collision (`state.rs:747`, `app/update/tick.rs:30-38`):** `App::terms` is `HashMap<String, TermSnapshot>` keyed by agent id only; two open folders both have `"lead"` and collide. `Backend::watch_terminal` + `watch_terminal_extra` only watch 2 terminals at once.
- **Unscoped window events (`app/view.rs:9-71`):** Keyboard events (`Shortcut`, `Escape`, `CycleTab`, `raw_key`), `FileDropped`/`FileHovered`/`FilesHoveredLeft`, and voice `KeyUp` drop `win: iced::window::Id`. Today, typing in a second window would send keys to the main window's agent.
- **No per-tab menu (`state.rs:495`, `screens/tabs.rs:458`):** `TabMenu` has only `More` and `Add`.
- **Engine `activate` overwrites front tab (`am-engine/src/engine.rs:709-725`):** Starting a background-restored floor via `Engine::activate` mutates `AppState.active` and writes `app.json`. Moving an unstarted background tab must start it without changing the saved front tab.
- **Single-instance focus (`am-engine/src/single_instance.rs:72,79`):** `each()` uses a **substring** match (`windows(s.prefix.len()).any(...)`) for `"Agent Monitor"`. A moved window titled `"<folder> — Agent Monitor"` would also match `"Agent Monitor"`, risking a second launch focusing a moved window instead of the main window.
- **Screen-share hiding (`am-app/src/appcapture.rs:17-52`):** `AppWin` tracks only `Main` and `Pop`; moved windows must also register their HWND so `hide_app_from_capture` covers them.
- **Window placement (`am-app/src/winstate.rs`):** `window.json` stores only one `WinState` for the main window; per-folder moved-window size/position (D3) needs a keyed map in `window.json` (preserving backwards compatibility).

### 9.2 Step 1 — Refactor with No Visible Change (Prerequisite)

1. **Key terminals by `(FloorId, String)`:** Change `App::terms` to `HashMap<(FloorId, String), TermSnapshot>`. Generalize `Backend::watch_terminal_extra` (or add `watch_window_terminal(win, floor, agent)`) so `EngineBackend` streams every watched `(floor, agent)` pair cleanly.
2. **Tag window-scoped input messages with `iced::window::Id`:** Attach `win` to `Shortcut`, `Escape`, `CycleTab`, `raw_key`, `ComposerMsg::{Dropped, DragOver}`, and `VoiceMsg::KeyUp` in `app/view.rs:9-71`. Route every event strictly to the window that generated it.
3. **Add per-tab menu (`TabMenu::Tab(TabKey)`):** Right-click a tab (via `mouse_area::on_right_press`) or click its `⋯` button to open `"Move to new window"` (disabled with tooltip when only 1 tab exists), `"Close tab · Ctrl+W"`, `"Copy folder path"`, `"Show in Explorer"`.
4. **Add `Engine::start_floor(&self, floor: &str)`:** New `Cmd::StartFloor(FloorId)` in `am-engine/src/engine.rs` + `Backend::start_floor` that removes the floor from `background` and calls `f.start_all()` **without** modifying `AppState.active` or saving `app.json`.

### 9.3 Step 2 — Reduced Floor Window (`window-move-m24.html`)

- **Truth & ownership:** The engine's tab list stays the single source of truth for order and restart. "Moved" is UI-only state: `moved_windows: HashMap<iced::window::Id, MovedFloorWin>` (holding `tab_key`, `floor_id`, `selected`, `panes`, `term_focused`, `term_grid`, `window_w`, `win_size`, `modal` for close-tab/recording only, `capture: CaptureWin`).
- **Main window:** Hides moved tabs from the tab strip while keeping their index in `app.tabs` and keeping `"N of 20 tabs"` unchanged. Shows a title-bar chip `"N folder(s) in another window"` (clicking focuses/lists them). If the active tab is moved, main window switches front tab to the nearest remaining tab (and updates saved `active` so saved front tab is never a moved folder).
- **Floor window content (D6):**
  - Title: `"<folder> — Agent Monitor"`; update `single_instance::focus_window` to match title **prefix** `"Agent Monitor"` (not substring) so a second app launch always focuses the main window (OQ4).
  - No tab bar.
  - Floor header: folder name, M23.6 working/idle mark, M24a workflow flag, **Move back to main window**, **Open in main window ▸** (Board, Plan, Chat, Memory, Guardrails, Settings — focuses main window and switches it to that screen/tab or rejoins as decided in M24b detail plan).
  - Recording bar when a recording runs in this folder.
  - Agent list, selected agent's terminal, and composer — rendered via an explicit view context `(tab, selected, terms)` passed into `screens/floor.rs` and `screens/composer.rs` (instead of reading `app.floor`/`app.selected`).
- **Close, rejoin, quit, and persistence rules (D1, D2, D3, D9, G8):**
  - Closing a moved window (window `X` or **Move back**): removes `MovedFloorWin`, returns the tab to its exact original index in the main tab bar, brings it to front, highlights for ~2 s; agents and recordings keep running uninterrupted.
  - `Ctrl+W` inside a moved window: closes that folder with the existing close-tab / recording confirmation modal shown inside that window.
  - Closing the main window while moved windows are open: shows one confirmation `"Quit Agent Monitor? N folders are open in other windows. Their agents stop, and the folders come back as tabs next time."` (**Quit** / **Cancel**; recording quit dialog asks first if recording).
  - Restart: all folders reopen as tabs in one main window in saved order.
  - Size/position remembered per folder in `window.json` (`folders: BTreeMap<String, WinState>`, clamped via `WinState::clamped` / `position_on`).
  - `PopOut` terminal window stays open while its floor is shown in **any** window (main or moved).

### 9.4 M24b Outline Tasks and Acceptance Criteria

| ID | Owner | Outline Task | Criteria |
|---|---|---|---|
| **M24b-B01** | BE | `Engine::start_floor` (`Cmd::StartFloor` without changing `AppState.active`) + `single_instance::focus_window` prefix match fix + unit tests. | M24b.4, M24b.8 |
| **M24b-F01** | FE | Step 1 refactor (no visible change): `terms` keyed by `(FloorId, String)`, multi-window terminal watch in `Backend`, window ID on key/drop/voice events, per-tab menu (`TabMenu::Tab(TabKey)`). | M24b.1, M24b.2, M24b.3 |
| **M24b-F02** | FE | Step 2 reduced floor window: `MovedFloorWin`, explicit context refactor for `screens/floor.rs` + `screens/composer.rs`, `screens/floor_win.rs`, title-bar moved-folders chip, `AppCapture` per moved window, per-folder `window.json` persistence. | M24b.4, M24b.5, M24b.7 |
| **M24b-F03** | FE | Close/rejoin/quit/popout lifecycle: rejoin in exact tab order, main-window quit confirmation with moved count, `Ctrl+W` inside moved window, `PopOut` visibility rule. | M24b.5, M24b.6 |
| **M24b-F04** | FE | FakeBackend multi-window tests: key typed in window B never reaches window A's agent; file drop & voice target the owning window; rejoin restores exact original tab order; restart restores all tabs in main window; saved `active` is never a moved tab. | M24b.2, M24b.5, M24b.6 |
| **M24b-T01** | TST | Automated suite + multi-window manual check & screenshots (`window-move-m24.html`). | M24b.1–8 |
| **M24b-R01** | REV | Code review against detailed M24b plan and `architecture.md`. | M24b.1–8 |

| Code | Outline Criterion |
|---|---|
| **M24b.1** | `App::terms` is keyed by `(FloorId, String)` so two open folders' `lead` terminals never collide. |
| **M24b.2** | A key press, file drop, or voice release in window B never reaches window A's agent (proven by FakeBackend test). |
| **M24b.3** | Per-tab menu (right-click or `⋯`) shows "Move to new window" (disabled when only 1 tab), "Close tab · Ctrl+W", "Copy folder path", "Show in Explorer". |
| **M24b.4** | Moving a folder (including an unstarted background tab) opens a reduced floor window (agents, terminal, composer, Move back, Open in main window, recording bar) without changing the saved front tab. |
| **M24b.5** | Closing a moved window (or clicking Move back) returns the tab to its exact original index in the main tab bar while agents and recordings keep running. |
| **M24b.6** | Closing the main window with moved windows open asks one confirmation (after recording confirmation if active), then quits cleanly; next launch opens all folders as tabs in one main window in saved order. |
| **M24b.7** | Moved window size and position are remembered per folder in `window.json` (clamped to connected screens) and `hide_app_from_capture` covers moved windows. |
| **M24b.8** | Second launch of Agent Monitor focuses the main window, not a moved floor window. |

---

## 10. Open Questions for the User

All 11 major scope decisions (D1–D11) are already settled. Only four small implementation details remain; unless you ask to change them, implementation proceeds on the recommended defaults after plan and mockup approval.

| # | Question | Recommended answer |
|---|---|---|
| **OQ1** | **Sidebar entry for Workflow:** Add a `"Workflow"` item under Floor in the sidebar (below `"Plan"`, with a subtle dot when flagged) in addition to the floor header button and flag banner, or keep it only in the floor header and banner? | **Both (sidebar item + floor header/banner)** so the user can open the workflow editor from any screen without switching back to Agents first. |
| **OQ2** | **Clicking "Workflow: none · Create" after dismissing the flag:** Open the Creator's **From template / Empty** choice screen, or pre-load the generic template right away? | **Open the From template / Empty choice** (consistent with clicking "Create workflow" on the banner and `review-m24-scope.md` §4.2). |
| **OQ3** | **Start-brief `Project rules: <path>` line when only a parent folder has `CLAUDE.md`/`AGENTS.md`:** Include the line only when a workflow file exists in the project root, or also point to a parent folder's file? | **Project root only.** Avoids injecting unrelated parent workspace rules (like `D:\Koding\CLAUDE.md`) into sub-projects for non-Claude CLIs. |
| **OQ4** | **M24b second launch focus (`single_instance.rs`):** When Agent Monitor is launched a second time while moved floor windows are open, should it always focus the **main** window (requiring a small prefix-match fix in `single_instance.rs`)? | **Yes, focus the main window.** Matching the prefix `"Agent Monitor"` instead of a substring prevents `"<folder> — Agent Monitor"` from stealing focus. |

---

## Orchestrator review (lead, 2026-12-18) — overrides the sections above where they differ

Plan and the four mockups checked (all render, no script errors). One correction:

- **L1 — No double load for Claude.** Section 4.6 tells every agent "Project rules: <AGENTS.md>. Read it first." A Claude agent already gets `AGENTS.md` through the `@AGENTS.md` line in the folder's own `CLAUDE.md`, and gets `CLAUDE.md` itself automatically. For Claude, add the line only when the folder has an `AGENTS.md` and its own `CLAUDE.md` does not import it (bridge off). Other providers follow section 4.6 as written.

Open questions from the Planner (OQ1-OQ4) and the Designer (D-Q1 tab flag badge, D-Q2 saving with unfilled placeholders, D-Q3 per-tab menu trigger) go to the user with their recommended answers; the recommended answer applies unless the user says otherwise.

### User approval (2026-12-19)

The user approved the M24 plan and mockups ("approve m24 plan"), with the recommended answers to the Planner's OQ1-OQ4 and the Designer's D-Q1 to D-Q3. M24a product code starts only after the M23a installer is built (one shared tree); the spike M24a-S01 starts now.
