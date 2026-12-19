# M24 scope review (before planning)

Reviewer: `m24-review` (Opus 5.5), 2026-12-18. Card AMN-75. No product code, board or mockup was changed.

## 1. Verdict: POSSIBLE WITH CHANGES

All three items can be built. Five statements on the board must change first:

1. **The `CLAUDE.md` bridge is required, not optional.** Claude Code reads `AGENTS.md` only when no `CLAUDE.md` exists in the folder **or any parent folder**. `D:\Koding\CLAUDE.md` exists. So for every project under `D:\Koding`, a new `AGENTS.md` alone never reaches a Claude agent.
2. **The provider list on the board is partly wrong.**
   - agy reads `AGENTS.md`, not `CLAUDE.md`. So a folder with only `CLAUDE.md`, like this project, gives agy and Codex agents no instructions at all.
   - OpenCode reads `CLAUDE.md` only when there is no `AGENTS.md`.
3. **The editor's split rule loses or changes text if it is taken literally.** These cases break it: a `#` line inside a code block, nested bullets, numbered lists, and the line endings. It needs a byte-exact round-trip rule (G4).
4. **M24.3 is much larger than "a tab menu action".**
   - There is no per-tab menu today.
   - `App` holds one front floor. `app.floor` alone is used 104 times in 29 files.
   - Key presses, dropped files and terminal snapshots are not tied to a window.
   - The engine's `activate` changes the saved front tab.
   - Build a reduced "floor window" first. Full main-window copies come later, if at all.
5. **Split the milestone.** M24a = M24.1 + M24.2, medium to large. M24b = M24.3, large. They touch different code and carry different risks.

**How this was checked.**
- "Code" = read in the source.
- "Probe" = I ran the installed CLI in a scratch folder under `%TEMP%` (deleted afterwards). I used `claude -p` (Haiku) and `agy --no-server -p`, so nothing touched the user's running app or agents.
- "Strings" = text found inside the installed CLI binary or bundle. That is good evidence of behaviour, but not a run.
- "Inferred" = not proven.
- No build and no test run. Paths are under `app\crates\`.

## 2. Items

| Item | Verdict | Reuse (code) | Missing, contradictory or wrong | Main risk | Size |
|---|---|---|---|---|---|
| M24.1 detect and flag | Possible with changes | Engine scan loop (a `scan_*` in its own module, architecture §4). Tab badges: `am-app\src\screens\tabs.rs` `badges()`. Floor header: `screens\floor.rs`. App-wide saved state: `am-core\src\appstate.rs:24-37` (add the dismissed folders here) | No `regex` crate in any `Cargo.toml`: a plain case-insensitive name compare does the same job. Claude also reads `.claude\CLAUDE.md` (strings), so leaving it out flags folders that are fine for Claude. Nothing says what to show when a parent folder's file applies. The flag must not crowd the tab's M23.6 working/idle mark or the M17 combined badge | False flags, or a flag that hides the real problem: one provider sees the file and another does not | S |
| M24.2 creator and editor | Possible with changes | `am-core\src\fsutil.rs:12` `atomic_write`. Markdown preview: `am-app\src\screens\md.rs` (it has no tables, so a table shows as raw text). Dialog pattern: `Modal::EditConfirm` (`app\state.rs:511`). Agents' text boxes: `text_editor::Content` as in `ProvUi` (`state.rs:643-652`) | Claude bridge (G1). Wrong provider facts (G2). Split rule (G4). No diff code exists (write a small line diff or add `similar`). Running agents (G6). Files must be read and written in core and engine, not in `am-app` (G5) | Round trip changes the user's file. Agents follow different instructions | L (core and engine M, UI M) |
| M24.3 folder in its own window | Possible with changes (reduced window); full copy of the main window is XL | `iced::daemon` already opens extra windows: `main.rs:121-140`, `app\update\popout.rs:112,192`, `overlay.rs:204`. View dispatch per window id: `app\view.rs:80-91`. Close per window: `app\update\popout.rs:47-63`. Snapshots of tabs that are not in front already go to `Tab.snap` (`app.rs` `apply_floor`). Drafts are already keyed by tab (`composer.rs:199`) | No per-tab menu (`TabMenu` has only `More` and `Add`, `state.rs:493`). The `App` view state is single-window (G3). Terminal snapshots are keyed by agent id only, so two `lead`s collide. Keys, drops and voice are not tied to a window (`view.rs:7-70`). Engine `activate` changes the saved front tab (`am-engine\src\engine.rs:709-725`). Screen-share hiding covers only Main and Pop (`appcapture.rs:17`) | Keys typed into the wrong agent. A refactor that breaks screens in the main window | L (reduced); XL (full) |

## 3. Mistakes and gaps, most serious first

### G1. A new `AGENTS.md` does not reach Claude agents on its own (M24.2), confirmed by probe

Claude Code 2.1.352, `claude -p`, each case in its own scratch folder:

| Folder contents | Did Claude see the codeword written in `AGENTS.md`? |
|---|---|
| `AGENTS.md` only | Yes |
| `AGENTS.md` + `CLAUDE.md` (without an import) | **No** |
| `AGENTS.md` + `CLAUDE.md` holding only the line `@AGENTS.md` | Yes |
| `AGENTS.md` in the parent folder, run in a child folder | Yes (parent folders are read) |
| `CLAUDE.md` in the parent folder, `AGENTS.md` in the run folder | **No**: the parent's `CLAUDE.md` turns `AGENTS.md` off |

- Strings in `claude.exe` match this. The setting `instructionFiles` defaults to `claude-md-or-agents-md` ("AGENTS.md if a project has no CLAUDE.md"). Another value is `claude-md-and-agents-md`.
- Changing the user's Claude settings is a bigger, global step. The import line is local and visible, so I recommend the import line.
- The user's `D:\Koding\CLAUDE.md` (the career workspace) is a parent of every project under `D:\Koding`. So the last row of the table is the normal case here.
- **Board text (M24.2, replace the "Gap" bullet):** "Reach (probe 2026-12-18, Claude 2.1.352): Claude reads `AGENTS.md` only when no `CLAUDE.md` exists in the folder or any parent. On Save the app therefore makes sure the folder's `CLAUDE.md` has the line `@AGENTS.md`. If there is no `CLAUDE.md`, it creates one with that line. If there is one, it adds the line at the top. The change is shown in the save review with a tick box (default on). The app never edits a parent folder's file."

### G2. Which file each CLI reads (M24.2; also changes the meaning of M24.1)

| Provider (installed version) | Reads at start | Evidence |
|---|---|---|
| Claude Code 2.1.352 | `CLAUDE.md`, `CLAUDE.local.md`, `.claude\CLAUDE.md` (folder and parents). `AGENTS.md` only when no `CLAUDE.md` exists. Supports the `@file` import | Probe (5 cases above) and strings |
| agy 1.6.0 | `AGENTS.md`. **Does not read `CLAUDE.md`.** Also `GEMINI.md` (strings list `GEMINI.md AGENTS.md`) | Probe: AGENTS-only folder → seen; CLAUDE-only folder → not seen. The `GEMINI.md` part is from strings |
| Gemini CLI 0.71.1 | `GEMINI.md` (`DEFAULT_CONTEXT_FILENAME`). The setting `context.fileName` can name others. Has an import processor (`importFormat`) | Strings. The `@AGENTS.md` import inside `GEMINI.md` is **inferred** |
| OpenCode 2.3.2 | `AGENTS.md`. Also `CLAUDE.md` when Claude compatibility is on, but dropped when `AGENTS.md` exists (`J0e`/`z0e` in the binary) | Strings |
| Codex 0.172.0 | `AGENTS.override.md`, then `AGENTS.md` (`codex-home\src\instructions`) | Strings |
| Cursor (`cursor-agent`) | Not installed. Its docs say `AGENTS.md` and `.cursor\rules` | **Unverified** |

What follows:
- A folder with only `CLAUDE.md` (this project) gives agy, Codex and Gemini agents nothing. Only the app's start brief reaches them.
- One `AGENTS.md` reaches everyone only with bridges:
  - Claude: `@AGENTS.md` in `CLAUDE.md` (G1).
  - Gemini: a `GEMINI.md` holding `@AGENTS.md`, to be checked by a spike before it is relied on.
  - Fallback for all providers, including custom ones and agents whose working folder is outside the project folder: one line in the start brief, "Project rules: `<root>\AGENTS.md`. Read it first."
- **Board text (M24.2, provider bullet):** "Per provider (`research-subscriptions.md` gets the table and evidence): Claude needs the `@AGENTS.md` bridge. agy, Codex and OpenCode read `AGENTS.md` themselves. Gemini reads `GEMINI.md`, so the bridge is written only when the floor has a Gemini agent (spike first). Cursor is unverified. The start brief names the workflow file for every provider."

### G3. M24.3: the view state is single-window, and more of it than the board lists (code)

- `App` (`am-app\src\app\state.rs:659-744`) holds one front floor and its view state. Counted uses outside tests:

  | Field | Uses | Files |
  |---|---|---|
  | `floor` | 104 | 29 |
  | `modal` | 60 | 12 |
  | `screen` | 38 | 13 |
  | `active` | 38 | 9 |
  | `selected` | 22 | 9 |
  | `detail_tab` | 10 | 6 |

  `save_view`, `restore_view` and `activate` (`app.rs:396-431`) swap one tab in and out of these fields.
- Ownership per window and per app:

| Belongs to each window | Stays app-wide (one) |
|---|---|
| shown tab; `floor` snapshot; `screen`, `selected`, `detail_tab`, `filter`, `filter_text`, `archived_open`; `panes`; `drawer`; `terms` (key them by **floor + agent**, two floors both have `lead`); `term_focused`, `term_grid`, `term_find`; `tab_menu`, `drag`/`drag_from` (main only); `modal`; `window_w`/`win_size`; the composer's drag-over flag; `error`/toast; the screens' UI state (`board_ui`, `queue_ui`, `mem_ui`, ...) keyed by floor or left in the main window | backend, settings, providers, `skip`, `ignore_limit`; `media` (one recording slot); `voice` (target = the focused window's composer); `usage_win`; `overlay`; `popout` (one; docks back to whichever window shows its floor); `recent`, `closed`; `ticks`; `app_capture` (but every new window must get the hide-from-sharing handle) |

- Events are not tied to a window. `view.rs:7-70` turns key presses into `Shortcut`, `Escape`, `CycleTab` and `raw_key` without the window id. `FileDropped`, `FileHovered` and voice `KeyUp` also drop the id. Today a key typed in a moved window would go to the main window's selected agent. Each of these messages must carry the window id.
- `PopOut` closes "when another tab comes to the front" (`state.rs:64`). With two windows the rule becomes "when its floor is no longer shown in any window".
- `activate_floor` → `Engine::activate` (`am-engine\src\engine.rs:709-725`, thread arm `453-457`) saves the folder as the front tab and starts a background-restored floor. Moving a folder that has not started yet must start it **without** changing the saved front tab. That needs a new command (for example `StartFloor`).
- `single_instance::focus_window` finds the window by its title prefix (`am-engine\src\single_instance.rs:79`). Moved windows need a title that cannot match first. Inferred risk: a second launch could focus a moved window.
- `winstate` saves one window place (`window.json`). Places per folder need a new map.
- Can Iced 0.14's daemon open a second full window cleanly? Yes (code): `window::open` plus `view(win)` dispatch already serve three extra window kinds. The limit is the app's own state, not Iced.
- **Smallest design that works:**
  - The engine's tab list stays the only truth for order and restart. "Moved" is a flag in the UI only, a map from tab key to window id. A moved tab is hidden from the main tab bar and keeps its place in the order.
  - Rejoin = clear the flag, so the tab reappears where it was. Restart rejoins with no code: the engine restores all tabs.
  - The moved window shows **one folder** and no tab bar:
    - the floor header (with a "Move back to main window" button);
    - the agent list;
    - the selected agent's terminal and composer;
    - the queue count;
    - an "Open in main window" button for everything else (board, memory, settings, dialogs).
  - Screens used there take an explicit context `(tab, selected, terms)` instead of reading `app.floor`/`app.selected`. Do this only for `floor.rs`, the terminal pane and `composer.rs`.
- **Board text (M24.3, replace the first bullet and the risk bullet):** "A new per-tab menu (right-click a tab, or its `⋯`) gets 'Move to new window'. The folder opens in a floor window: floor header with 'Move back to main window', agent list, the selected agent's terminal and composer, and an 'Open in main window' button for the other screens. It leaves the main tab bar but keeps its place in the tab order. One folder per window. Key presses, dropped files and voice go to the window they happened in. Terminal snapshots are keyed by floor and agent. Moving a folder that has not started yet starts it without changing the saved front tab. A full main-style window (own tab bar, all screens and dialogs) is not in this milestone."

### G4. The editor's split rule changes real files if it is taken literally (M24.2; example file read)

The example (`agents\lead\attachments\q-ed56e5199b\CLAUDE.md`, 181 lines) contains:
- CRLF line endings throughout;
- an H1 followed by a paragraph, i.e. text before the first `##`;
- `###` under `## Agents`, with a table and a paragraph;
- nested bullets under `## Rules`, indented two spaces;
- numbered lists with nested bullets (`## Work queue`, `## Features ...`, `## Priority order`);
- nested bullets indented 3 spaces under items 1-9 and 4 spaces under items 10-21 (lines 91-163), because the number is wider;
- a heading directly followed by a list with no blank line (`## Priority order`).

Under the board's rule, `## Rules` and `## Agents` would not be "pure bullet lists" and would open as Description, which is safe. But "split by `#`/`##` with a regex" would also split on a `# comment` inside a fenced code block, and "written as `- ` bullets" would turn a numbered list into bullets.

**Rules for the plan (all testable):**
1. **Split.** A section starts at a line matching `^#{1,2} ` **outside fenced code blocks** (``` or ~~~). `###` and deeper stay inside the section's body. Everything before the first heading, including any front matter (`---` block), is the "Intro" section.
2. **Raw storage.** Each section keeps its exact bytes: the heading line, the body and the trailing blank lines. An unedited section is written back byte for byte. **Test:** `render(parse(f)) == f` for the example and for fixtures with CRLF, LF, mixed endings, a BOM, no final newline, a fence holding `#` lines, a setext heading and a table.
3. **List mode** only when every non-blank body line is a top-level `- `, `* ` or `1. ` item with no indented continuation. Remember the marker, so a numbered list stays numbered. Everything else opens as Description, where the text is kept verbatim: never re-flowed, never "written as a paragraph".
4. **Line endings.** Edited and new text uses the file's main line ending (CRLF in the example). A new file uses CRLF on Windows. Keep the BOM and the final newline as found.
5. **Headings.** A renamed section changes only its heading text and keeps its level.

- **Board text (M24.2, editor bullet):** "Editor: split at `#`/`##` lines outside code fences (deeper headings stay in the section). An unedited section is written back byte for byte. A section opens as List only when it is a flat bullet or numbered list (the kind is kept); otherwise as Description, kept verbatim. Text before the first heading is the Intro section. Test: opening and saving the example with no edit gives an identical file."

### G5. Where the file code goes (architecture rule; code)

Architecture §8: `am-app` must not read or write files, and must not import `am_core`/`am_engine` in a screen.
- `am-core\src\workflow.rs`: the pure parse and render, the template, the line diff and the name match.
- `am-engine\src\workflow.rs`:
  - `scan_workflow` (a `read_dir` of the root every scan, about 5 s, no file watcher);
  - `EngineCommand::WorkflowOpen | WorkflowSave { expect_hash } | WorkflowDismissFlag`;
  - `EngineEvent::Workflow(WorkflowView)`.
- Save is refused when the file's hash differs from `expect_hash` (the conflict check). The write is atomic (`fsutil::atomic_write`).
- No `regex` crate is needed: `name.eq_ignore_ascii_case("AGENTS.md")` matches the user's regex exactly.

### G6. Agents that are already running (M24.2)

- Claude: the instruction files are read when a session starts. A `/clear` or a restart reads them again (inferred).
- The app **resumes** Claude sessions (M22). Whether a resumed session re-reads `CLAUDE.md` is **unverified**: spike it in the plan.
- Others: read at start (inferred).
- Recommendation: after a save, show "3 running agents use the old version." Offer the tick box "Tell them now" (default on). It sends a queued `note` through the queue (Feature 12): "The workflow file `<path>` changed. Re-read it before your next step." No forced restart.

### G7. M24.1 details the board leaves open

- **Files that count:** root `CLAUDE.md`, `AGENTS.md`, `.claude\CLAUDE.md`. Names only, case-insensitive. `GEMINI.md` and `CLAUDE.local.md` do not count; `CLAUDE.local.md` is personal and usually git-ignored.
- **Parent folders:** still flag. If a name match exists in a parent folder (walk up to the drive root, names only), add the line "A parent folder's file also applies: `D:\Koding\CLAUDE.md`". Probe: Claude reads it.
- **Where:** a small mark on the tab, placed after the M23.6 working/idle mark and outside the M17 combined badge, with a tooltip. A one-line banner in the floor header: "No CLAUDE.md or AGENTS.md in this folder" · **Create workflow** · **Dismiss**. Dismissed folders are saved in `appstate` (app data), never in the project folder.
- **This app's own floor:** the floor folder is the project root; `.agentmonitor\` is never inspected. `D:\Koding\AgentMonitor` has `CLAUDE.md`, so no flag. No flag on the welcome screen.
- **When:** check at floor open, after a save, and on each engine scan (one `read_dir`). Not on every UI tick.
- **Reach line (recommended, user decision D7):** under the banner or in the editor, show "Read by: Claude ✓ · agy ✗ · Codex ✗", only for the providers that agents on this floor use. This catches the half-covered case of G2.

### G8. Close and rejoin rules (M24.3)

The user said "when all windows are exited, the folder that was moved joins again". The board's "closing the main window closes the app as today" fits only with a confirmation step:
- **Closing a moved window:** the folder rejoins the main tab bar in its old place and comes to the front. The floor keeps running. A recording keeps running.
- **Closing the main window while moved windows are open:** the dialog "Quit Agent Monitor? 2 folders are open in other windows. Their agents stop, and the folders come back as tabs next time." Quit / Cancel. A running recording asks first, as today (M10-F03).
- **Restart:** all folders come back as tabs in one main window, in the saved order. The saved front tab is never a moved folder (G3).
- **Closing a tab (Ctrl+W) inside a moved window** closes the folder with the existing confirmation. The dialog shows in that window; it is the only dialog the floor window needs besides the recording one.

## 4. Mockup plan (Designer)

Style: build on `design\styles.css`, `m10.css` and the M23a pattern (`folder-tabs-m23a.html`, `composer-m23a.html`, `styles-m23a.css`):
- the same title bar and the same sidebar "On this page" index;
- a live state switcher at the top;
- tokens matching `theme.rs`: `SP_*`, `TS_*`, `R_*`, `H_CONTROL` 32, `H_ROW` 40, `W_DIALOG` 560; Segoe UI and Cascadia Mono;
- dark and light themes; flat 1 px borders, no shadows.

One new stylesheet: `styles-m24.css`. One file per screen:

### 4.1 `workflow-flag-m24.html`: the flag (M24.1)
- **States (switcher):**
  - No file: tab mark and banner.
  - No file, parent file applies: banner plus the parent line.
  - Dismissed: no mark; a quiet "Workflow: none · Create" in the floor header.
  - OK (AGENTS.md + bridge): no flag.
  - Half covered: CLAUDE.md only, the floor has an agy agent, the reach line shows ✗.
  - Narrow window: the banner wraps.
- **Controls:** tab mark with tooltip "No CLAUDE.md or AGENTS.md in this folder"; banner buttons **Create workflow** and **Dismiss**; **Show again** in the floor's `⋯` menu after a dismiss.
- **Text:**
  - "No CLAUDE.md or AGENTS.md in this folder. Agents start without project rules."
  - "A parent folder's file also applies: D:\Koding\CLAUDE.md"
  - "Read by: Claude ✓ · agy ✗ · Codex ✗"
- **Show next to the M23.6 working/idle mark and the M17 badge** on a crowded tab bar (20 tabs).

### 4.2 `workflow-creator-m24.html`: create a workflow (M24.2)
- **States:**
  1. Start choice: **From template** / **Empty**.
  2. Editing with the template loaded.
  3. One section switched List ↔ Description, showing what happens to its text (List → Description joins rows; Description → List splits only when every line is a list item, otherwise disabled with the tooltip "Text has more than list items").
  4. Preview tab.
  5. Save review dialog.
  6. Saved, with a toast.
  7. Error (folder read-only).
- **Controls:**
  - Left: list of sections with drag handle, add (**+ Section**), remove, up and down.
  - Right, the selected section: **Title** text box. Content type: segmented **List** | **Description**. List rows: one text box each, **+ Add item**, remove ×, reorder, and **Bullets** | **Numbered**. Description: one multi-line box in mono text.
  - **Intro** box for the text under the title.
  - Top: file name (`AGENTS.md`, fixed for a new file), **Preview** | **Edit** tabs.
  - Footer: **Cancel**, **Review and save**.
- **Save review dialog:**
  - The file path and the full new text, or the diff for existing files.
  - Tick box (default on) "Add `@AGENTS.md` to CLAUDE.md so Claude agents read it". It shows "creates CLAUDE.md" or "adds 1 line at the top of CLAUDE.md".
  - Tick box (only when the floor has a Gemini agent) "Add `@AGENTS.md` to GEMINI.md".
  - The reach table: provider → reads it ✓/✗.
  - Tick box (default on) "Tell the 3 running agents to re-read it".
  - Buttons **Back** and **Save**.
- **Template content (generic; placeholders in angle brackets):**
  - `# <Project name>`, and the intro: "<One line: what this project is.>"
  - `## Rules` (List): "Code goes in `<folder>`." · "Write progress in `<folder>`, one file per agent per day." · "Never commit; the user commits." · "Ask before deleting files or running anything that cannot be undone." · "When all tasks are done, remove the agents you created."
  - `## Agents` (List): "Planner: turns the request into a step-by-step plan with tasks." · "Designer: designs the screens as mockups (only when there is UI)." · "Developer: builds from the plan and mockups." · "Tester: tests each acceptance criterion; reports pass or fail per criterion." · "Reviewer: reviews the code against the plan; blocks until issues are fixed." · "Documentation: keeps progress notes and user docs current."
  - `## Work queue` (List, Numbered): "Planner" · "Designer (only when the task has UI). No code starts until the user approves the plan and mockups." · "Developers" · "Tester" · "Reviewer" · "Documentation".
  - `## Features and acceptance criteria` (Description): "1. **<Feature>**\n   - <What must be true for it to be done.>"
  - `## Specs` (List): "Plan: `<docs/plan.md>`" · "Build and run: `<docs/run.md>`".
  - No provider or model names (they are project-specific). The Designer shows that placeholders are highlighted until replaced.

### 4.3 `workflow-editor-m24.html`: edit an existing file (M24.2)
- **States:**
  1. Open: a choice between `AGENTS.md` and `CLAUDE.md` when both exist; also `.claude\CLAUDE.md` when present.
  2. The example split: Intro (H1 + paragraph), "Rules" as Description because of its nested bullets, "Work queue" as Numbered List, "Agents" as Description holding the `###` table.
  3. A section opened as Description with the chip "Kept as written": tables, code blocks and sub-headings are not reformatted.
  4. Unsaved changes: a dot on the edited sections and **Save** enabled.
  5. **Conflict:** the file changed on disk.
  6. Save review (diff of only the changed sections, plus the bridge tick box when the file is `AGENTS.md`).
  7. Opening a file that is not UTF-8 or larger than 1 MB: refused with the reason.
- **Controls:** the same as the creator, plus **Reload**, **Compare** (disk vs mine), and **Open in editor** (the system's default editor).
- **Text:**
  - Conflict banner: "AGENTS.md changed on disk at 14:02 since you opened it. Saving is off. Reload (your edits are lost) or Compare."
  - Kept chip tooltip: "This section has content the editor does not model (table, code, sub-headings, nested lists). It is saved exactly as you leave it."
  - Empty-section warning: "Section has no content; it will be saved as a heading only."

### 4.4 `window-move-m24.html`: a folder in its own window (M24.3)
- **States:**
  1. Main window, right-click on a tab (or its `⋯`) showing the new **tab menu**: "Move to new window", "Close tab · Ctrl+W", "Copy folder path", "Show in Explorer". "Move to new window" is disabled with a tooltip when it is the only tab.
  2. Main window after the move: the tab is gone and the "N of 20 tabs" count is unchanged. A small title-bar chip "1 folder in another window" brings it to the front.
  3. **The floor window:**
     - title "<folder> — Agent Monitor";
     - floor header with the folder name, the working/idle mark and the workflow flag, plus the buttons **Move back to main window** and **Open in main window ▸** (Board, Memory, Settings ...);
     - agent list, terminal, composer;
     - no tab bar.
  4. Floor window, narrow.
  5. Two floor windows plus the main window (a small diagram of the three).
  6. Closing the floor window: the folder reappears in the main tab bar at its old place, highlighted for 2 s.
  7. Closing the main window while floor windows are open: the quit dialog.
  8. Next start: one main window with all tabs in order. A caption explains it.
  9. A recording running in a moved folder: the recording bar shows in the floor window.
- **Text:**
  - Quit dialog: "Quit Agent Monitor? 2 folders are open in other windows. Their agents stop, and the folders come back as tabs next time." Buttons **Quit** / **Cancel**.
  - Tooltip: "Move back to main window: the folder returns to the tab bar; agents keep running."

## 5. Decisions only the user can make (recommended answer first)

1. **Closing a moved window returns its folder to the main window, or closes the folder?** Returns it; agents keep running. (Board default 1.)
2. **Are moved windows restored as separate windows after a restart?** No: they rejoin as tabs, as the user said. (Board default 2.)
3. **Is a moved window's size and place remembered per folder?** Yes, per folder, used the next time that folder is moved. (Board default 3.)
4. **Claude bridge:** on saving `AGENTS.md`, create or update `CLAUDE.md` with `@AGENTS.md`? Yes, shown in the save review, tick box default on. Never touch a parent folder's file.
5. **Running agents after a save:** send them a queued note to re-read the file? Yes, default on. No forced restart.
6. **Moved window content:** a reduced floor window (agents, terminal, composer; other screens open in the main window) or a full main-style window? Reduced now; full parity only if the user asks after using it.
7. **Show which providers read the file ("Read by: Claude ✓ · agy ✗")?** Yes, in the editor and save review. On the banner only when the floor has such an agent.
8. **Files that silence the flag:** root `CLAUDE.md`, `AGENTS.md`, `.claude\CLAUDE.md`? Yes, these three. The user named only two.
9. **Closing the main window while moved windows are open:** quit everything after one confirmation? Yes.
10. **Split M24 into M24a (workflow file) and M24b (own window)?** Yes. M24a first.
11. **Gemini bridge (`GEMINI.md` with `@AGENTS.md`)?** Only when the floor has a Gemini agent, after a spike.

## 6. Recommended order and split

1. **M24a: workflow file.**
   1. Spikes (half a day): Claude resume and clear re-read (G6); Gemini `@` import; confirm the Cursor docs if it gets installed. Results go into `research-subscriptions.md` with the probe table of G1 and G2.
   2. Core: `am-core\src\workflow.rs` (parse, render, template, diff, round-trip tests on the example and fixtures).
   3. Engine: `am-engine\src\workflow.rs` (scan, flag, open, save with hash check, bridge, note to agents) and a flow test.
   4. UI: flag (4.1), creator (4.2), editor (4.3). The Designer can start on all three after the user's decisions. Planner writes `plan-m24.md`.
2. **M24b: folder in its own window**, after M24a or alongside it (other files: `am-app` window and view state).
   1. First a refactor with no visible change: key `terms` by floor and agent; tag key, drop and voice messages with the window id; a per-tab menu; an engine `StartFloor` that leaves the front tab alone.
   2. Then the floor window (4.4).
   3. The Tester needs a fake-backend test for "a key typed in window B never reaches window A's agent" and for rejoin order.
3. Then the Tester, the Reviewer and the installer, as usual.

Probe folders were deleted. No `target-*` folder was created.
