# M27 | AI jobs by temps, AI-assisted PRDs, templates, board drag and drop, undo/redo, Agents list scrolling

AMN-173 · Planner (m27-plan, Opus 5.5) · 2026-12-23 · Scope: board.md `## M27` (M27.1 to M27.8).
**User review gate:** no product code starts until the user approves this plan and the M27 mockups.

Fixed user decisions (not reopened here): every AI review (workflow and PRD) runs in a **new temp**, which replaces the M26b isolation gate; provider and model are **two dropdowns** fed by the Providers settings; undo/redo history is **in memory only**; the Agents list scrolls **both ways with a pinned name column**.

Line numbers below are from the tree on 2026-12-23. They move, so the function names are the stable reference.

---

## 0. What the code has today (checked)

| Fact | Where |
|---|---|
| Workflow review is fail-closed. With no runner it emits `Unavailable` "No provider has a verified deny-by-default subscription isolation boundary". Production `take_runner()` always returns `None`; only unit tests inject a runner. | `am-engine/src/workflow_review.rs:35-45`, `:144-147` |
| The review runs a worker thread and channel (`Run`, `Runner`), a deadline, joins on close, re-hashes sources at the end and saves the last success to `workflow-review.json`. | `workflow_review.rs:15-25`, `:213-274`, `:276-324` |
| Review input is rebuilt and checked by the engine: file, draft (base must equal disk master) or drift pair, capped at `MAX_FILE_BYTES`. | `workflow_review.rs:56-106` |
| The API has `WorkflowReviewStart/Cancel/Last` and `WorkflowEvent::Review` with phases `Preparing, Running, Completed, Cancelled, Unavailable, Failed`. | `am-engine/src/api.rs:669-680`, `api/workflow.rs:240-279` |
| The UI review panel shows a button per model and a blocking "Review unavailable" line. It remembers the choice in `app.json` extra `workflowReviewChoice`. | `am-app/src/screens/workflow.rs:1981-2319`, `engine_backend.rs:957-978`, `bridge.rs:213-219` |
| Temps start through `start_temp_with(req, parent, duty, prompt)`: worktree if asked, registry, limit gate, session and brief. A limit refusal tears the temp down and notes the lead; only `assist` duty is dropped quietly. | `am-engine/src/spawner.rs:180-303`, `:306-346` |
| The temps switch and cap are checked only for spawn-request files. Temps the app starts for the user (meeting notes) bypass both. | `spawner.rs:76-80`, `meeting_notes.rs:403-404` |
| The meeting-notes temp is the model for an app-owned temp: custom brief, `isolate: false`, parent `user`, timeout teardown, `notes_temp_ended` called from teardown, `tasks.json` snapshot. | `meeting_notes.rs:324-354`, `:356-436`, `:458-503`; `teardown.rs:464` |
| A temp's `done` starts teardown (`DoneToChat` or `DoneToAgents`). Teardown removes the agent folder. | `router.rs:76-152`, `teardown.rs:1-12` |
| An app-duty temp left behind by a crash is swept when the floor opens. | `assist.rs:389-402` (`assist_sweep`) |
| Login refusal sets `rt.not_logged_in` and `start_error` and does not start the session. A limit refusal uses `block_start_by_limit`. | `am-engine/src/session.rs:89-131`, `:136-185` |
| PRD templates are Markdown. `section_count` counts all headings with level > 0 and is **checked on load** (`sha != entry.sha256 \|\| count != entry.section_count` fails). | `am-core/src/prd_template.rs:274-290`, `:320-330` |
| The document model already has `###` subsections (level 3) with subtree move and remove helpers, and the PRD editor has "Add subsection". The template builder has only flat "+ Add section". | `am-core/src/workflow.rs:112-130`, `:609-690`; `am-app/src/screens/prd.rs:1060-1073`; `screens/prd.rs:2081-2112`; `app/update/prd_m26.rs:100-108` |
| Delete template sits at the bottom of the template panel with an inline confirm. | `screens/prd.rs:2140-2165` |
| A PRD is created from free text by `create_custom_document(title, owner, milestone, text)`. | `am-engine/src/prd.rs:200-250` |
| The board moves cards only through ← → buttons and the Status list. `BoardMove { card, to }` has no expected-from check (`move_to` just sets the status under the tasks lock). | `screens/board.rs:1-3`, `:286-309`; `am-engine/src/board.rs:450-464`; `am-core/src/board.rs:541-548`, `:758-769` |
| Iced 0.14 `mouse_area` runs its child first and skips its own handlers when the child captured the event, so a `button` card swallows the press. `mouse_area` has `on_press/on_release/on_move/on_enter/on_exit`. `pin`, `float`, `stack` and `scrollable::on_scroll` + `operation::scroll_to` exist. | `iced_widget-0.14.2/src/mouse_area.rs:219-246`, `:329-366`; `scrollable.rs:144,164`; `iced_runtime-0.14.0/src/widget/operation.rs:31` |
| One window-wide event listener already turns left-button release into `WindowDragEnd(win)` and Esc into `WindowEscape(win)`. | `am-app/src/app/view.rs:9-71`, `app.rs:1024-1034` |
| Iced `text_input` does not capture Ctrl+Z/Ctrl+Y (the control character is filtered and the event stays `Ignored`). `text_editor` has a `key_binding` hook. `find_focused()` is an operation, and both widgets take `.id()`. | `text_input.rs:1015-1036`; `text_editor.rs:313`, `:1119`; `iced_core-0.14.0/src/widget/operation/focusable.rs:201` |
| The Agents list: the header sits outside the vertical `scrollable`; the columns mix `FillPortion` and fixed widths; the actions are drawn over the right end of each row (`ACT_W = 276`). There is no horizontal scroll. | `am-app/src/screens/floor.rs:18-28`, `:255-280`, `:383-391`, `:740-790` |
| Env stripping removes API-key names and every `*_API_KEY` / `*_APIKEY`, plus `CLAUDE_CODE_*`. `GITHUB_TOKEN` is kept on purpose (asserted in a test). `ANTHROPIC_AUTH_TOKEN` is the only `*_TOKEN` stripped. | `am-engine/src/provider.rs:451-500`, `:571-595`, `:1079` |
| The installer exits silently (log only) on a missing or unowned registration and on a mismatched `/DIR`. | `installer/agent-monitor.iss:403-411` |

---

## 1. M27.1 + M27.2 + M27.3: one AI-job service

### 1.1 Shape

New engine module **`am-engine/src/ai_job.rs`** with its own state `AiJobs` on `Floor`. It is the only code that starts, watches and ends an AI temp. Workflow review, PRD review and PRD generation are thin callers.

```
UI ── AiJobStart{job, kind, provider, model, input} ──▶ Floor::handle ─▶ ai_job::start
                                                                   │ checks, writes input bundle
                                                                   ▼
                                       start_temp_with(req, "user", duty="ai-job", brief)
                                                                   │
temp reads input.md ──▶ writes out.md ──▶ outbox {act: done} ──▶ router (duty ai-job: consume)
                                                                   ▼
                       teardown ─▶ ai_job_temp_ended(temp, why) ─▶ validate out.md, hash check
                                                                   ▼
                                   EngineEvent::AiJob(AiJobEvent{job, phase, result, warnings})
```

### 1.2 Files on disk

| Path | Writer | Content |
|---|---|---|
| `.agentmonitor/ai-jobs/` | engine | One stable working folder for every AI temp (one trust entry in `~/.claude.json`, not one per job). |
| `ai-jobs/<job>/job.json` | engine | kind, provider, model, temp id, state, times, input hashes, step. |
| `ai-jobs/<job>/input.md` | engine | Exactly what the temp reviews or writes from, **including unsaved drafts** (sent by the UI in the command). |
| `ai-jobs/<job>/context/` | engine | Read-only copies for context (`board.md`, `tasks.json`, the PRD template). They are copies, so the temp never needs the live files. |
| `ai-jobs/<job>/out.md` | **temp** | The only file the temp may write. |
| `.agentmonitor/workflow-review.json` | engine | Last successful workflow report (kept from M26b). |
| `.agentmonitor/prds/reviews/PRD-N-<yyyymmdd-hhmmss>.md` | engine | PRD review reports; newest 10 per PRD kept. |
| `.agentmonitor/prds/drafts/<draft>/` | engine | Unaccepted AI PRD: `draft.md`, `review.md`, `meta.json` (prompt, template, models, times). |

Paths come from new `FloorLayout` methods (`ai_jobs()`, `ai_job(id)`, `prd_reviews()`, `prd_drafts()`). The job folder is deleted when the job ends, except a failed one, which is kept for 24 h so its log can be read (swept at floor open).

### 1.3 API (new `am-engine/src/api/ai_job.rs`)

```rust
EngineCommand::AiJobStart(Box<AiJobRequest>)
EngineCommand::AiJobCancel { job: String }
EngineCommand::AiJobList                      // current jobs + last result per subject, after restart
EngineCommand::PrdReviewHistory { id: String }
EngineCommand::PrdDraftAccept { draft: String, title: String, owner: String, milestone: String, text: String }
EngineCommand::PrdDraftDiscard { draft: String }
EngineEvent::AiJob(AiJobEvent)

struct AiJobRequest { job: String /* UI uuid */, kind: AiJobKind, provider: String, model: String, input: AiJobInput }
enum AiJobKind { WorkflowReview, PrdReview, PrdWrite, PrdGenerateReview }
enum AiJobInput {
    Workflow { target: WorkflowReviewTarget, expected: Vec<WorkflowRevision>, draft: Option<WorkflowReviewDraft> },
    Prd      { id: String, expect_hash: String, draft: Option<String> },          // None = saved version
    Generate { prompt: String, template: TemplateRef, reviewer: Option<(String, String)>, regenerate_of: Option<String> },
}
enum AiJobPhase { Waiting, Starting, Running, Completed, Cancelled, Failed, Refused, Interrupted }
struct AiJobEvent { job, kind, phase, step: Option<String> /* "writing" | "reviewing" */, reason: Option<String>,
                    temp: Option<String>, started_at: Option<String>, result: Option<AiJobResult>, warnings: Vec<String> }
```

`WorkflowReviewStart`, `WorkflowReviewCancel` and `WorkflowEvent::Review` are **deleted** (callers move to `AiJob*`). `WorkflowReviewLast` stays (it reads `workflow-review.json`). The types `WorkflowReviewTarget`, `WorkflowReviewDraft` and `WorkflowReviewReport` are kept.

### 1.4 Life of a job

| Step | Rule |
|---|---|
| Start checks | Provider known and model in that provider's list (no silent substitution). Login state not `NotLoggedIn` (from the cached check; `Unknown` is allowed, and the temp's own check decides). One running job **per kind per floor**: a second one is `Refused` "A PRD review is already running". The input is rebuilt and verified by the engine (workflow: the `input()` of `workflow_review.rs`; PRD: hash of the saved file equals `expect_hash`, and the draft is at most 1 MiB). |
| Temps switched off | `Refused` with reason "Temps are switched off (Guardrails → Temps). Turn them on to run AI reviews." Nothing starts. |
| Cap reached | `Waiting` with reason "Waiting for a temp slot (3 of 3 in use)". It starts by itself when a slot frees, and Cancel removes it. It is not written to `spawn-requests/`, so the lead never sees it. |
| Usage limit | `start_temp_with` refuses. AI-job temps join `assist` in the quiet path: generalise `drop_assist_by_limit` to `is_app_duty()` (`assist` or `ai-job`), with no note to the lead. The job becomes `Refused` with the limit text and reset time. |
| Login refusal | `ai_job::tick` sees `rt.not_logged_in` or `start_error` on the job's temp, tears it down and sets `Failed` "Not logged in to <provider>: <reason>". |
| Start | `SpawnRequest { cwd: ai-jobs/, isolate: false, name: "AI review" or "AI PRD writer", provider, model }`, parent `user`, duty `ai-job`, and a custom brief (`ai_job_brief.rs`). Permission mode and skip-permissions follow the provider/model setting, as for every temp (open question Q6). |
| Brief | It names `input.md` and `context/`, asks for a fixed Markdown report shape, says "Do not create, change or delete any file except `out.md`. Do not message anyone except the final done.", and ends with: write `out.md`, then ONE `done` to `user`. |
| Match | `AiJobs` maps temp id ↔ job id. Only the router's consume path and `ai_job_temp_ended` read that map. A late or stray `done` from any other agent is never taken as a result. |
| Done | `router.rs`: a `done` from a temp with duty `ai-job` calls `teardown_start(sender, "done", TeardownOnDone::None)` and files the outbox message to `.sent` (no chat post, nobody woken). `teardown.rs::remove_temp` calls `ai_job_temp_ended(id, why)` next to `notes_temp_ended`. |
| Result | `out.md` must exist, be UTF-8, non-empty and at most 1 MiB. Otherwise `Failed` "The AI agent ended without a valid report". Then the hash check (1.5) runs, the result is saved (1.2) and `Completed` is emitted. |
| Cancel | `teardown_start(temp, "cancelled")`, then `Cancelled`. Cancelling a `Waiting` job drops it at once. |
| Timeout | `EngineConfig::ai_review_timeout` (default 15 min) and `ai_write_timeout` (default 20 min), then teardown and `Failed` "Timed out after 15 min". |
| Crash | The temp's session ends (state `stopped`, no `done`) and stays so for `ai_job_exit_grace` (10 s): teardown and `Failed` "The AI agent stopped before it reported". |
| Floor close / app quit | Running jobs are torn down (non-blocking teardown, as today) and `job.json` is marked `interrupted`. |
| App restart | `ai_job_sweep()` at floor open (like `assist_sweep`): tear down `ai-job` temps left behind and mark open `job.json` files `Interrupted`. `AiJobList` reports them, and the UI offers **Run again**. A PRD draft already saved survives. |
| Budgets and breaker | AI temps count toward the cap, the floor budget and the breaker (no exemptions, unlike `assist`). |

### 1.5 The temp must not write the reviewed file

- **Before the start**, the engine records SHA-256 of a watch set: the reviewed file(s), `savedconfig.md`, `AGENTS.md`, `CLAUDE.md`, `.claude/CLAUDE.md` (workflow), `PRD-N.md`, `prds/index.json` (PRD), and `board.md` and `tasks.json` (always).
- **At the end** (any outcome, including cancel and timeout) it hashes them again. Each changed file becomes a warning on the event: "`AGENTS.md` changed while the review ran (by the AI agent or someone else). Nothing was restored. Check the file." No file is restored or overwritten.
- When the reviewed file changed, the report is still shown but marked **stale** (the M26b rule), and **Apply rewrite** is disabled.
- **Results never touch disk files.** A suggested rewrite (a fenced block tagged `workflow-rewrite` or `prd-rewrite`, exactly one, complete and at most 1 MiB) loads only into the editor as an unsaved draft with a diff. Only the normal Save writes it, with its existing conflict checks.

### 1.6 `workflow_review.rs`: keep, change, delete

| Part | Fate |
|---|---|
| `input()`, `review_diff()`, `revisions_match()` | **Keep**. They build and verify the input bundle. |
| `workflow_review_last()` and its safe-read checks | **Keep**. |
| Report persistence (`atomic_write_json` of `WorkflowReviewReport`) | **Keep**, moved into a `save_report()` called from the job's completion. |
| `workflow_review_start/cancel` | **Change** into adapters that build `AiJobInput::Workflow` and call `ai_job::start/cancel`. |
| `Runner`, `Run`, `ReviewState.runner`, the worker thread and channel, `take_runner`, `workflow_review_tick`, `workflow_review_close` (the `join`) | **Delete**. |
| The "Unavailable … isolation" branch and the UI's `workflow_review_available()` | **Delete**. |
| Unit tests with the synthetic runner | **Rewrite** against a fake temp: `start_sessions: false`, write `out.md`, drop a `done` into the temp's outbox, tick. |
| `scripts/appcontainer-probe/`, `docs/spike-m26b-appcontainer.md` | Not built (not workspace members). Keep them as evidence. No code depends on them. |

### 1.7 PRD review (M27.2)

- **Review with AI** appears in the PRD editor toolbar and as a row action in the PRD list. It uses the same picker component and the same job service.
- **Unsaved edits:** a dialog asks **Review saved version** or **Review my current draft**. The default is the draft when the editor is dirty.
- The report shape is: Gaps · Unclear or untestable requirements · Missing acceptance criteria · Conflicts with board/plan · Risks · Suggestions · optional `prd-rewrite` block. The context holds `board.md`, the `tasks.json` cards with `prd: PRD-N`, and the PRD's milestone section.
- Each report is saved to `prds/reviews/PRD-N-<time>.md` (newest 10 kept). The panel shows a history list (time, model, stale flag) and opens any of them.
- A rewrite opens a diff (current editor text vs the proposal) with **Load into editor as draft**. The user saves.

### 1.8 AI Assisted PRD Generation (M27.3)

| Step | What happens |
|---|---|
| 1. Ask | **AI Assisted PRD Generation** in the PRD list header opens a page in the PRD menu view: "What do you want?" (a large text box), a template choice (Built-in, Blank, or a custom template), **Writer** provider + model, **Reviewer** provider + model, or "No review". |
| 2. Write | `AiJobKind::PrdWrite`. The input holds the prompt and the template text (structure only). The writer writes the PRD body to `out.md`: `##` sections and `###` subsections, with no `# PRD-N` header and no metadata (the app adds those). |
| 3. Save draft | The engine strips a leading `# Title` line (kept as the suggested title) and saves `prds/drafts/<draft>/draft.md` and `meta.json`. The draft now survives restart. |
| 4. Review | When a reviewer is chosen, a second temp starts on the reviewer model (`PrdGenerateReview`, same job id, step "reviewing"). It writes a report and an optional `prd-rewrite` block, saved to `review.md`. Both steps count as one job for the one-per-kind rule. |
| 5. Preview | The PRD menu view shows **AI drafts** above the PRD list. The preview page renders `draft.md` (read-only markdown), the review notes beside it, and **Apply reviewer's revision** when a rewrite exists (it becomes the preview text; the original stays as "writer version"). |
| 6. Decide | **Accept**: a dialog for title (suggested), owner, milestone, then `PrdDraftAccept` → `create_custom_document`. The draft folder is deleted and the new PRD opens in the editor. **Edit**: opens the text in the structured editor as an unsaved new PRD; Save does the same as Accept. **Regenerate**: optional extra instruction, then a new job with `regenerate_of`. The old preview stays until the new one is ready, and the user then picks which to keep. **Discard**: asks first, then deletes the draft folder. |

Where an unaccepted preview lives: `.agentmonitor/prds/drafts/<draft>/`. It is not in `prds/index.json`, has no PRD id, is not shown to agents (PROTOCOL.md says drafts are not PRDs), and the newest 10 are kept (open question Q3).

### 1.9 Provider + model dropdowns (shared component)

- `am-app/src/screens/ai_pick.rs`: `pick_list` Provider, then `pick_list` Model.
  - Providers come from `app.providers` (Providers settings), labelled with their login state ("Codex · not logged in").
  - Models come from `handoff::models_for_provider`, with the default model marked "(default)".
- Changing the provider reloads the list and preselects that provider's default model.
- A warning row appears when any limit window of that provider (and Antigravity group) is ≥ 90%, or the limit is stale or unknown. **Run** is disabled for a logged-out provider or an unknown model, with the reason.
- The last choice is remembered per use (`workflowReview`, `prdReview`, `prdWriter`, `prdReviewer`) in `app.json` extra `aiJobChoices`. The old `workflowReviewChoice` is read once as a fallback, and a choice no longer valid is revalidated and shown as unavailable rather than swapped.

### 1.10 Review view frame

A **Close** button at the top right of the review panel (workflow and PRD) returns to the editor. Closing does not cancel a running job: the strip "AI review running · 2:14 · Cancel" stays in the editor toolbar.

---

## 2. M27.4 PRD templates

### 2.1 Data model and backward compatibility

- A template stays **Markdown** (`tpl-<uuid>.md`). A subsection is a `###` heading under a `##` section: the same `Section { level: 3 }` the PRD editor already uses. No new file format, so every saved template loads unchanged.
- `PrdTemplateEntry` gains `#[serde(default)] subsection_count: usize`, filled on save. Old `index.json` entries read 0 and are recounted on the next open without failing.
- **`section_count` keeps its meaning** (all headings with level > 0). Changing it would break the load check at `prd_template.rs:283-288` for every saved template. The UI shows "5 sections · 7 subsections" as `section_count - subsection_count` and `subsection_count`.
- Creating a PRD from a template already carries `###` text through `create_custom_document` (no change). A test proves it.

### 2.2 Builder

- The section list shows subsections indented under their parent.
- **+ Add subsection** is enabled when a `##` or a `###` is selected and inserts after the selected subtree, using `crate::workflow::add_subsection` as the PRD editor does.
- Remove section removes its subtree, with a confirm when it has subsections.
- Move up and down use the existing subtree helpers.

### 2.3 Delete template

- When a **custom** template is open, a header row at the top of the page shows the template name and **Delete template** (danger). The old bottom button is removed.
- The click opens a confirm dialog: "Delete template "<name>"? It is removed for every project. PRDs made from it stay." with **Delete** and **Cancel**.
- Built-in templates show no Delete; the built-in template is not in the store and cannot be opened for edit.
- A delete that fails on a revision conflict says so and refreshes the list.

---

## 3. M27.5 Board drag and drop

### 3.1 Chosen approach: `mouse_area` + app-level drag state + `stack`/`pin` ghost (no custom widget)

A custom widget would mean writing layout, scrolling and overlay code against `iced::advanced`, which is expensive to keep working across Iced updates. The standard widgets cover everything needed:

| Part | How |
|---|---|
| Card | The card body becomes `mouse_area(container(...))`, no longer a `button` (a button captures the press, `mouse_area.rs:241`). `on_press` → `DragArm{card, from}`; `on_release` without a drag → select the card, so a click works as today. The ← → buttons stay buttons. |
| Start | `BoardDrag { card, from, start, pos, over: Option<Status>, window }` on `BoardUi`. The drag starts only after the pointer moves 6 px (no accidental drags). |
| Pointer | One `mouse_area` around the whole board body: `on_move(p)` gives the position inside the board, and the ghost is drawn in a `stack` layer with `pin(card_ghost).x(p.x).y(p.y)` in the same coordinates. No window coordinates are needed, so it is correct in moved folder windows too. |
| Drop target | Each column is wrapped in `mouse_area` with `on_enter/on_exit` → `over`. The target highlight (accent border + tint) shows when `over != from`. |
| Drop | `on_release` of the board area → `BoardDrop{card, from, to}` when `over` is a different column. Releasing anywhere else, or the existing `WindowDragEnd(win)` outside the board, cancels. |
| Cancel | Esc (`WindowEscape(win)`, also when a column took focus), window `Unfocused`, the pointer leaving the board area, or a tab or screen switch. |
| Scrolling | Columns keep their `scrollable`, so the wheel scrolls them during a drag. Edge auto-scroll: while dragging within 24 px of a column's top or bottom edge, each Tick sends `operation::scroll_by` to that column's `scrollable::Id`. The drop target is the column, not a position, so scroll offsets never matter. |
| Moved windows | The drag state holds the `window::Id` and the floor id. Events from another window are ignored. Two windows cannot drag at once (a new arm cancels the old one). |
| By-PRD view | Drag is off there (it has no status columns). The buttons stay. |

### 3.2 Conflicts with outside edits

- New command `BoardDrop { card, from, to }` (engine `board_drop`) uses `with_board` and a new `Board::move_from(id, from, to)`:
  - The card is missing → refused "AMN-12 no longer exists".
  - The status is not `from` → refused "AMN-12 moved to doing elsewhere. Not moved."
  - Otherwise it moves. The log entry is the same as `board_move` with `"by": "user", "via": "drag"`.
- In the UI, a board update during a drag that removes the card or changes its status cancels the drag with the same notice.
- Status rules: any column to any column, the same as the Status list. Done keeps the assignee (the app restores it as today). **Keyboard and buttons are unchanged.**

---

## 4. M27.6 Undo/redo in every text box

### 4.1 One shared mechanism: `am-app/src/undo.rs` + two wrappers in `ui.rs`

```rust
ui::undo_input(key: UndoKey, placeholder, value: &str, on_input: impl Fn(String) -> Message) -> TextInput
ui::undo_editor(key: UndoKey, content: &text_editor::Content, on_action: impl Fn(Action) -> Message) -> TextEditor
UndoKey { field: &'static str, scope: String }   // e.g. ("prd.section.body", "floor3/PRD-4/s7")
```

- **Recording without per-screen code.**
  - `undo_input` maps each input to `Message::Undo(UndoMsg::Input { key, before: value.to_owned(), after_msg: Box<Message>, before_msg: Box<Message> })`, where `before_msg = on_input(before)` and `after_msg = on_input(new)`.
  - `App::update` records the step and then runs `after_msg`, so the screen's own handler still does its job (dirty flags and so on).
  - Undo replays the stored `before_msg`. No getter or setter per field is needed.
- **Editors.**
  - `undo_editor` wraps only `Action::Edit(_)`, taking a snapshot of `content.text()` and the cursor before the edit.
  - Undo sends the field's own `on_action(SelectAll)` and then `on_action(Edit(Paste(old)))` as one `UndoMsg::Replay(vec)`, so the handler marks the field dirty as for typing.
  - The same `key_binding` adds Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z as `Binding::Custom(Message::Undo(..))` so the editor captures them while focused. The composer's existing `key_binding` (history Up/Down, `screens/composer.rs:92-110`) gets the same three keys.
- **Text inputs.**
  - Ctrl+Z is not captured by `text_input`, so the global listener (`app/view.rs`) maps a free Ctrl+Z/Ctrl+Y/Ctrl+Shift+Z to `UndoMsg::Request(win, dir)`.
  - When the terminal is focused (`term_focused`) the key goes to the terminal as today (`raw_key`). Otherwise the app runs `find_focused()` (through `iced_runtime::task::widget`; FE confirms the re-export path) and applies undo to the returned id.
  - When nothing is focused, nothing happens.
- **Ids.** Every wrapped widget gets `.id(Id::from(key.to_string()))`, so focus lookup and history use one key.

### 4.2 Rules

| Topic | Rule |
|---|---|
| Steps | Consecutive typing in one field joins into one step until a 1 s pause, a word boundary after a space, a cursor jump, or a paste/cut (its own step). |
| History size | 200 steps per field. 16 MiB in total across the app; the least recently used field's history is dropped first. A value over 1 MiB is not recorded (that field's history resets). |
| Lifetime | Memory only. It is dropped on app exit, on closing a folder tab (all keys with that floor's scope) and when the scope ends (PRD closed, dialog closed). Nothing goes to disk. |
| Secret fields | No history, and Ctrl+Z does nothing: every `.secure(true)` input (`screens/connections.rs:239-242` secret value), the Providers env editor (`screens/providers.rs:281-290`, it can hold tokens), and any field whose key is marked `secret`. Their wrappers are `ui::plain_input`, which takes a reason. |
| Focus | Undo acts only on the focused field. Switching fields keeps each field's own stack. |
| Programmatic changes | Only edits that come through the wrapper are recorded. When a recorded `before` differs from the last `after` of that key, something else changed the text, so the stack restarts with the new text as its base (loads, refresh from disk, section switch, Send clearing the composer). Five user actions that replace text call `undo::record_external(key, before, after)` so they are one undoable step: **Load rewrite into editor** (workflow, PRD), **Insert image reference** (PRD), **voice transcript** into the composer, **composer history recall** (Up/Down), and **template section edit regenerating the template Markdown**. |
| Existing shortcuts | No Ctrl+Z/Ctrl+Y binding exists today (`shortcuts.rs:100-150`). Add them to the shortcut sheet under "Text boxes". Agent terminals keep their keys. Esc, Ctrl+A/C/V/X are unchanged. |

### 4.3 Every place (61 call sites in 23 screen files + composer + chat)

| Screen file | Fields (text_input = I, text_editor = E) | Owner task |
|---|---|---|
| `screens/prd.rs` | search I 242 · alt text I 647 · title I 855 · owner I 880 · milestone I 891 · custom section title I 1206 · catalog title I 1265 · section heading I 1354 · list item E 1445 · description E 1505 · new PRD title/owner/milestone I 1897/1908/1918 | F3 |
| `screens/prd.rs` → `screens/prd_templates.rs` (moved) | template name I 2078 · section title I 2098 · section body E 2102 · template Markdown E 2116 | F4 |
| `screens/workflow.rs` | subsection title I 1024 · section title I 1114 · list item I 1233 · description E 1282 | F2 |
| `screens/board.rs` | filter I 517 · card title I 910 · deps I 984 · new card title I 1182 · new card deps I 1206 · prefix I 1303 | F5 |
| `screens/floor.rs` | agent filter I 232 · terminal search I 1285 | F6 |
| `screens/composer.rs` | composer E 666 | F7 |
| `screens/chat.rs` | chat box E 1244 | F7 |
| `screens/handoff.rs` | model I 225 · I 320 · new model I 533 · name I 560 · role I 574 · goal I 595 · note I 745 | F7 |
| `screens/form.rs` | field helper I 368 (all agent-form inputs) · goal E 697 | F7 |
| `screens/providers.rs` | field helper I 269 · env editor E 287 (**secret, excluded**) | F7 |
| `screens/connections.rs` | port I 116 · secret value I 239 (**secret, excluded**) | F7 |
| `screens/automations.rs` | helper I 71 · helper E 86 | F7 |
| `screens/ask.rs` | search I 194 · answer E 395 | F7 |
| `screens/memory.rs` | search I 168 · cap I 531 | F7 |
| `screens/guard_m5.rs` | budget I 96 · threshold I 120 | F7 |
| `screens/queue.rs` | queued item edit E 361 | F7 |
| `screens/activity.rs` I 150 · `assist.rs` I 379 · `eventlog.rs` I 420 · `guardrails.rs` I 526 · `media.rs` I 362 · `meetings.rs` I 469 · `messages.rs` I 126 · `shortcuts.rs` I 66 · `skills.rs` I 64 · `tabs.rs` I 770 | one each | F7 |

A grep gate in the Tester's checklist enforces "every place": no bare `text_input(` / `text_editor(` / `te(` outside `ui.rs`, except `ui::plain_input` with a reason.

---

## 5. M27.7 Agents list: horizontal and vertical scrolling

- Layout in `screens/floor.rs::list_pane`, chosen with `responsive`:
  - When the pane is at least `MIN_TABLE_W` wide (the sum of fixed column widths, about 1,240 px), the layout stays as today: no horizontal scroll and actions on the right.
  - When it is narrower, it switches to a **pinned + scrolling** layout.
- Pinned + scrolling layout, three scrollables:

| Region | Widget | Scroll |
|---|---|---|
| Header, left | "AGENT" cell, fixed width 220 | none |
| Header, right | the other header cells | horizontal, no visible bar, follows body x |
| Body, left (pinned names) | group rows + name cells, fixed width 220 | vertical, no visible bar, follows body y |
| Body, right | the other cells **and the action buttons** (no longer drawn over the row), fixed column widths | **both directions**, visible scrollbars on overflow |

- Sync: the right body is the source. Its `on_scroll(viewport)` sends `AgentsScrolled{win, x, y}`, and the update returns `scroll_to(names, y)` + `scroll_to(header_right, x)`. The wheel over the names pane scrolls the body (`on_scroll` → `scroll_to(body, y)`). A move under 0.5 px is ignored to stop echo loops.
- Rows: each row is split into two parts that both send `SelectAgent` and draw the same selected and hover background. Hover is shared through an `agents_hover: Option<String>` set by `mouse_area` `on_enter`. Group rows (30 px) and agent rows (`H_ROW`) have fixed, equal heights in both panes. The row height, the terminal split and the actions are unchanged.
- The scrollable `Id`s are kept per window (`Id::unique()` in the main window and in each moved window's state), so Main, moved windows and the narrow layout each scroll alone. Archived (with its ▸ toggle) and Temps rows sit in both panes and stay reachable.

---

## 6. M27.8 follow-ups

1. **Installer message (S7).** At `installer/agent-monitor.iss:403` and `:410`, when not `WizardSilent`, show `SuppressibleMsgBox` (`mbError`, `MB_OK`):
   - unowned or missing registration: "Agent Monitor setup cannot update the installation registered at <folder>: the folder is missing or was not installed by this setup. Uninstall it from Settings → Apps, or delete the registry entry, then run setup again."
   - mismatched /DIR: "Agent Monitor is already installed in <folder>. Run setup without /DIR, or uninstall first to change the folder."
   Silent mode keeps log-only behaviour. No mockup.
2. **`*_TOKEN` stripping.** Add `is_token_var(k)`: any name ending in `_TOKEN`, except an allowlist of variables that a login or the agents' git tooling needs and that do not switch a provider to API billing: `GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN`, `GITHUB_ENTERPRISE_TOKEN`, `COPILOT_GITHUB_TOKEN`. It joins `should_strip_env`, `merge_provider_env` and the explicit list. The per-agent "allow API keys" opt-out also keeps tokens. The test at `provider.rs:1079` is updated (still asserts `GITHUB_TOKEN` is kept).
   **Login check (done for this plan, read-only):** no app login check reads a `*_TOKEN` variable (`provider_login.rs`, `provider_registry.rs`: only `ANTHROPIC_AUTH_TOKEN`, which is already stripped). `CLAUDE_CODE_OAUTH_TOKEN` (the `claude setup-token` subscription login) is **already** stripped today by the `CLAUDE_CODE_*` rule (`provider.rs:493-501`). B6 must still run every provider's login check and a one-line agent start with a sentinel `ZZ_TEST_TOKEN` set, and record in `docs/test-report-m27.md` that each still logs in. See Q5 for `CLAUDE_CODE_OAUTH_TOKEN`.

---

## 7. What remains from AMN-144 and AMN-147

| Left open | Taken over by |
|---|---|
| AMN-144: production review runner, report creation, rewrite applied end-to-end, B3/B5 acceptance | M27-B1 (service), M27-B2 (workflow adapter), M27-F2 (UI), Tester rows A1.x |
| AMN-144: drift partial-failure / concurrent path swap evidence | Tester row A9.2 (regression) |
| AMN-147: isolated runner, AppContainer, isolated auth, egress limits | **Dropped** by the user decision (review = temp). The lifecycle parts (cancel, timeout, reaping, last report restore) → M27-B1/B2 |
| AMN-147: 240 s deadline and process-level cancel | Replaced by the job timeout and temp teardown (1.4) |

Lead: close AMN-144 and AMN-147 as "superseded by M27" when the M27 cards are made.

---

## 8. Task split and file ownership

One Backend and one or two Frontend developers can run in parallel. **No file is owned by two tasks running at the same time.** Shared hub files (`api.rs`, `floor.rs`, `app/state.rs`, `app.rs`, `bridge.rs`) each have one owner, and others only call into new modules.

### Backend (Sonnet 5.5)

| Task | Content | Owns (only this task edits) | Mockup |
|---|---|---|---|
| **B0** API first | All new commands, events and types (1.3, `BoardDrop`), `FloorLayout` paths, `DUTY_AI_JOB` + `is_app_duty()`, `PrdTemplateEntry.subsection_count`. Stubs answer `Refused("not built")` so the FE can start. | `am-engine/src/api.rs`, `api/ai_job.rs` (new), `api/workflow.rs`, `am-core/src/layout.rs`, `am-core/src/registry.rs`, `am-core/src/ai_job.rs` (new: job.json, output checks, rewrite-block parser), `am-engine/src/floor.rs` (handle arms, tick and sweep calls only) | no |
| **B1** AI-job service | 1.1 to 1.5: start, wait/cap, limit/login, brief, done intercept, timeout, crash, cancel, sweep, hash watch, results. Flow test `tests/ai_job_flow.rs` with a fake CLI. | `am-engine/src/ai_job.rs`, `ai_job_brief.rs` (new), `router.rs`, `teardown.rs`, `spawner.rs`, `protocol.rs` (PROTOCOL.md: `ai-jobs/` and drafts are not for agents), `engine.rs` config fields | no |
| **B2** Workflow adapter | 1.6: rewrite `workflow_review.rs`, migrate its tests, keep `workflow-review.json`. | `am-engine/src/workflow_review.rs`, `tests/workflow_flow.rs` | no |
| **B3** PRD review + generation | 1.7, 1.8 engine side: inputs, report save and history, drafts store, accept/discard via `create_custom_document`, regenerate. | `am-engine/src/prd_ai.rs` (new), `tests/prd_ai_flow.rs` (new), `am-engine/src/prd.rs` (only to expose `create_custom_document` as `pub(crate)`) | no |
| **B4** Templates | 2.1: count subsections, recount old entries, `###` carried into a PRD (test). | `am-core/src/prd_template.rs`, `am-engine/src/prd_template.rs` | no |
| **B5** Board drop | 3.2: `Board::move_from`, `board_drop`, tests. | `am-core/src/board.rs`, `am-core/src/board_tests.rs`, `am-engine/src/board.rs` | no |
| **B6** Follow-ups | 6.1 installer message, 6.2 token rule + tests + login evidence. | `installer/agent-monitor.iss`, `am-engine/src/provider.rs` | no |

Order: B0 first (half a day), then B1 → B2 → B3. B4, B5 and B6 are independent of B1 and can be done in any gap.

### Frontend (Sonnet 5.5)

| Task | Content | Owns | Mockup |
|---|---|---|---|
| **F0** Scaffolding (first, short) | Wrapper variants `Message::AiJob(AiJobMsg)`, `Message::BoardDrag(DragMsg)`, `Message::Undo(UndoMsg)`, `Message::AgentsScroll(..)` with dispatch to new `app/update/*.rs` files. Hooks: `WindowDragEnd`/`WindowEscape` → board drag; Ctrl+Z/Y in `app/view.rs`. Bridge: replace `workflow_review_available/choice` with `ai_choice(use)`/`save_ai_choice`. `engine_backend.rs` maps `EngineEvent::AiJob`. Fake answers. | `app/state.rs`, `app.rs`, `app/view.rs`, `app/update/mod.rs`, `bridge.rs`, `engine_backend.rs`, `fake/backend.rs`, `fake_ai_job.rs` (new) | no |
| **F1** Shared AI UI | Picker (1.9), job strip (running, elapsed, Cancel, waiting, refused, failed, timeout, interrupted + Run again), warnings list, inert report view, rewrite diff. | `screens/ai_pick.rs`, `screens/ai_job.rs`, `ai_job.rs` (UI state, new), `app/update/ai_job.rs` | yes |
| **F2** Workflow review UI | Replace the model buttons and the isolation text with F1 parts, add Close at the top (1.10). | `screens/workflow.rs`, `workflow.rs`, `app/update/workflow.rs`, `fake_workflow.rs`, `workflow_map.rs` | yes |
| **F3** PRD review + generation UI | 1.7 and 1.8: list/editor buttons, saved-vs-draft dialog, review panel + history, generation page, AI drafts list, preview, accept/edit/regenerate/discard. `screens/prd.rs` is over 2,000 lines, so the new views go in `screens/prd_ai.rs`, and `screens/prd.rs` only gets the buttons and the AI drafts strip. | `screens/prd.rs` (after F4's cut), `screens/prd_ai.rs` (new), `prd.rs`, `app/update/prd.rs`, `app/update/prd_ai.rs` (new), `prd_map.rs`, `fake_prd.rs` | yes |
| **F4** Templates UI | 2.2, 2.3. **First** cut `template_panel` out of `screens/prd.rs` into `screens/prd_templates.rs` (one small edit to `screens/prd.rs`, merged before F3 touches it). | `screens/prd_templates.rs` (new), `app/update/prd_m26.rs`, `fake_prd_m26.rs` | yes |
| **F5** Board DnD | 3.1: drag state, card `mouse_area`, column targets, ghost, edge scroll, notices, disabled in By-PRD. | `screens/board.rs`, `board_drag.rs` (new), `app/update/board.rs` | yes |
| **F6** Agents list | Section 5. | `screens/floor.rs`, `app/update/floor.rs` | yes |
| **F7** Undo core + conversions | 4.1, 4.2: `undo.rs`, `ui.rs` wrappers, composer/chat bindings, shortcut sheet row, then the F7 rows of 4.3. Owners of F2/F3/F4/F5/F6 convert their own rows once `ui::undo_input/undo_editor` has landed. | `undo.rs` (new), `ui.rs`, `screens/composer.rs`, `screens/chat.rs`, `screens/shortcuts.rs`, `shortcuts.rs` + every screen file in the F7 rows | no (no visual change, only the sheet row) |

Parallel plan for two FE developers: **FE-A** does F0 → F1 → F2 → F3 → F4 (the AI and PRD side), and **FE-B** does F7 core → F5 → F6 → F7 conversions. F4's cut of `template_panel` lands before F3 starts editing `screens/prd.rs`. FE-B converts nothing inside FE-A's files.

---

## 9. Acceptance criteria (Tester)

Report PASS/FAIL per row in `docs/test-report-m27.md`. "Fake CLI" means a provider command set to a script that reads `input.md`, writes `out.md` and drops a done file, so the engine flow tests need no subscription. Live checks use a real Claude login at the end.

**A1 Workflow review (M27.1)**
1. The panel shows a Provider and a Model dropdown fed by Providers settings. Changing the provider reloads the models and preselects its default. The last choice comes back after an app restart.
2. A logged-out provider or a model not in the list disables Review with the reason. A limit window ≥ 90% shows a warning, and 89% shows none.
3. Review starts a temp with duty `ai-job` visible in the Agents list under Temps. The panel shows Running with elapsed time and Cancel. The isolation error never appears.
4. A valid `out.md` + done shows the report in the panel. It is saved to `workflow-review.json` and restored after a restart.
5. Cancel tears the temp down within 5 s and shows Cancelled. No temp is left in the registry.
6. A temp that never reports is torn down at the timeout (shortened in the test) and shows "Timed out".
7. Killing the temp's process shows "stopped before it reported" within 15 s.
8. Temps switched off → Refused with the Guardrails reason, and no temp starts. Cap full → Waiting, which starts by itself when a slot frees, and Cancel while waiting works.
9. A usage limit at 100% refuses with the reset time and sends **no** note to the lead. A not-logged-in provider fails with the login reason.
10. When the fake CLI changes `AGENTS.md` during the review, the panel shows the "changed while the review ran" warning, the report is marked stale, Apply rewrite is disabled, and the file is not restored.
11. A `workflow-rewrite` block loads only into the editor as a dirty draft with a diff. The file bytes on disk are unchanged until Save.
12. A review of an unsaved draft sends exactly the draft text (the `input.md` bytes equal the editor text).
13. Close at the top of the review frame returns to the editor while a job keeps running, and the toolbar strip shows it.
14. An app restart during a run shows Interrupted with Run again, and no `ai-job` temp remains after the floor opens.

**A2 PRD review (M27.2)**
1. Review with AI appears in the editor and on each PRD list row, with the same dropdowns (shared component).
2. With a dirty editor the user chooses saved or draft, and `input.md` matches the choice.
3. The report has the six sections. It is saved as `prds/reviews/PRD-N-<time>.md`, only the newest 10 are kept, and the history lists and opens them.
4. A second PRD review on the same floor is refused while one runs. A workflow review can run at the same time.
5. A `prd-rewrite` block opens a diff and loads as an unsaved draft. The PRD file is unchanged until Save.
6. Rows A1.5 to A1.10 and A1.14 pass for PRD review.

**A3 AI Assisted PRD Generation (M27.3)**
1. The page takes the text, a template (built-in, blank, custom) and separate writer and reviewer choices (or No review).
2. The writer and the reviewer run as two temps one after the other, on their own provider/model. The strip shows "writing" then "reviewing".
3. The preview shows in the PRD menu view under AI drafts with the review notes. Nothing is added to `prds/index.json` before Accept.
4. Accept asks for title (suggested), owner and milestone, and creates the next PRD-N with that body. Its sections and `###` subsections match the preview.
5. Edit opens it in the editor unsaved, and Save creates the PRD. Discard asks, then removes the draft folder.
6. Regenerate keeps the old preview until the new one is ready, then lets the user keep either.
7. An unaccepted preview survives an app restart. Only the newest 10 drafts are kept.
8. A writer failure (no `out.md`) shows Failed and keeps the user's text in the form.

**A4 Templates (M27.4)**
1. A template saved before M27 (no `subsectionCount`) loads, previews and creates a PRD unchanged.
2. Add subsection under a section, then save, reopen, and create a PRD: the subsection is a `###` under its `##`.
3. Delete template is at the top for a custom template, asks for confirmation, and Cancel keeps it. Built-in has no Delete.
4. Deleting leaves PRDs made from the template intact. A revision conflict shows a message and refreshes.

**A5 Board drag and drop (M27.5)**
1. Dragging a card to another column moves it. The target column is highlighted during the drag. A click without movement still selects the card.
2. Esc, a release outside a column or a focus loss cancels with no change.
3. Change the card in `tasks.json` from outside during a drag: the drop is refused with the "moved elsewhere" message, and the file keeps the outside value.
4. Dragging works after scrolling a column, with edge auto-scroll, and in a moved folder window.
5. The ← → buttons and the Status list still work. Done keeps the assignee. The By-PRD view has no drag.

**A6 Undo/redo (M27.6)**
1. In each file listed in 4.3, at least one field: type, Ctrl+Z undoes, then Ctrl+Y and Ctrl+Shift+Z redo.
2. Grep gate: no bare `text_input(`/`text_editor(`/`te(` outside `ui.rs`, except `plain_input` with a reason.
3. Secret value (Connections) and the Providers env editor: Ctrl+Z does nothing, and no history entry exists for them.
4. Undo acts only on the focused field. With the terminal focused, Ctrl+Z goes to the terminal.
5. Loading a file or switching sections resets that field's history. Apply rewrite, Insert image reference and composer history recall are each one undo step.
6. After an app restart no history exists. No file under `%APPDATA%` or the floor contains it.
7. 250 steps in one field keep the newest 200.

**A7 Agents list (M27.7)**
1. At 900 px width: horizontal and vertical scrollbars appear, the header scrolls horizontally with the rows, and the name column stays fixed.
2. Sleep, Hand off, Archive and Stop are reachable by scrolling right and work.
3. This works in Main, a moved window and the narrow layout, and each scrolls on its own.
4. Archived toggle and Temps rows are reachable. The row height and the terminal split are unchanged. At full width the layout is as today.

**A8 Follow-ups (M27.8)**
1. An interactive installer run against an unowned registration and against a mismatched `/DIR` shows the message box with the folder. A silent run only logs.
2. `FOO_TOKEN` set in the app's environment is absent in an agent's environment, for every agent. `GITHUB_TOKEN` and `GH_TOKEN` are present. The per-agent opt-out keeps only a token set in the provider's own environment settings (for example `FOO_TOKEN` typed there). It does not bring back an inherited `FOO_TOKEN`, the same as for inherited API keys (test report F-3).
3. Every installed provider's login check still passes with a `*_TOKEN` sentinel set (evidence per provider).

**A9 Regression**
1. M26b drift flows (B1/B2 rows) pass.
2. Drift partial-failure injection (left open in AMN-144) passes.
3. M25/M26a PRD editor, duplicate, images and template flows pass. Meeting notes temps still bypass the switch and cap.
4. `cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace -- --test-threads=1` (private `CARGO_TARGET_DIR`).

---

## 10. Risks

| Risk | Mitigation |
|---|---|
| An AI temp edits project files despite the brief (no sandbox any more, by user decision). | cwd is `ai-jobs/`, the input is copies, the watch-set hash warning, results never auto-write, and the brief forbids writing. The residual risk is accepted by the user decision; the warning makes it visible. |
| Skip-permissions temps act without prompts. | Q6 lets the user force ask mode for AI jobs. Default: follow the provider setting (prompts would stall a job nobody watches). |
| Reports quote private text into `prds/reviews/`. | The files stay inside `.agentmonitor/`. The panel says so once. |
| Temp start takes 10 to 40 s (a full CLI boot), slower than the old headless plan. | The strip shows "Starting…" with elapsed time. Timeouts are generous. |
| An AI temp holds a cap slot and blocks lead temps. | It respects the cap (Waiting, not stealing). One job per kind. |
| `find_focused` re-export path or `text_input` key handling changes in an Iced patch. | Iced is pinned to `=0.14.0`. F7 adds a test that Ctrl+Z reaches `UndoMsg::Request`. |
| `Paste` replay in editors triggers handlers that ignore non-edit actions. | Replay sends `SelectAll` then `Edit(Paste)`, and both pass through `perform`. F7 tests each editor handler. |
| Splitting agent rows into two panes breaks hover or selection parity. | Shared hover state; fixed heights. Test A7.4. |
| A `mouse_area` card loses the button's hover and press styling. | The mockup defines hover, armed and dragging styles. `mouse_area.interaction(Grab)`. |
| `*_TOKEN` rule strips something an agent's tools need (`NPM_TOKEN`, `HF_TOKEN`). | These are not provider logins, and agents still have their own config files. The allowlist can grow. Q5. |
| `screens/prd.rs` (2,171 lines) and `screens/workflow.rs` (2,319) grow further. | New views go in new files (`prd_ai.rs`, `prd_templates.rs`, `ai_job.rs`); only buttons are added to the big files. |

---

## 11. Screens and states for the Designer (`app/design/*-m27.html`)

| File | Screens and states |
|---|---|
| `ai-review-m27.html` | Shared parts: provider and model dropdowns (default marked, logged-out label, ≥ 90% warning, stale/unknown limit, unavailable remembered choice). Job strip: Starting, Running (elapsed, Cancel), Waiting for slot, Refused (temps off, limit with reset time, one already running), Failed (login, crash, invalid report), Timed out, Cancelled, Interrupted + Run again. Changed-files warning. Stale report. Rewrite diff. |
| `workflow-review-m27.html` | Workflow review panel with Close at the top, target choice, input preview, report, history-less last report, narrow + moved window. |
| `prd-review-m27.html` | Editor toolbar button and strip, list row action, saved-vs-draft dialog, review panel with history list, rewrite diff, narrow. |
| `prd-generate-m27.html` | Generation page (text, template, writer and reviewer pickers, No review), progress (writing → reviewing), AI drafts strip in the PRD list, preview with review notes and Apply reviewer's revision, accept dialog, regenerate compare, discard confirm, writer failure. |
| `prd-templates-m27.html` | Template page with header row and Delete at the top, delete confirm, section list with indented subsections, Add subsection, remove-with-children confirm, built-in (no Delete). |
| `board-dnd-m27.html` | Card hover, armed, dragging ghost, target column highlight, refused-drop notice, edge auto-scroll, By-PRD (no drag). |
| `agents-scroll-m27.html` | Full width (today), narrow with pinned names + both scrollbars, scrolled right showing actions, moved window, Archived open. |

No mockup is needed for undo/redo (only a row on the shortcut sheet), the installer message (text in 6.1) or the token rule.

---

## 12. Open questions for the user (each has a default the team uses if not answered)

| # | Question | Recommended default |
|---|---|---|
| Q1 | When the temp cap is full, should an AI review wait for a slot or be refused? | **Wait** (Waiting state with Cancel; starts by itself). |
| Q2 | When temps are switched off, should user-started AI reviews still run (as meeting notes do)? | **No**: refuse with the reason (board M27.1 asks for "a clear reason when temps are switched off"). |
| Q3 | Keep unaccepted AI PRD previews on disk so they survive a restart? | **Yes**, under `.agentmonitor/prds/drafts/`, newest 10. |
| Q4 | Timeouts? | **Review 15 min, writer 20 min, generation reviewer 15 min.** |
| Q5 | `*_TOKEN` rule: strip all `*_TOKEN` except `GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN`, `GITHUB_ENTERPRISE_TOKEN`, `COPILOT_GITHUB_TOKEN`? And keep stripping `CLAUDE_CODE_OAUTH_TOKEN` (today's behaviour; it breaks only a `claude setup-token` login)? | **Yes to both.** |
| Q6 | Should AI-job temps run with skip-permissions per the provider setting, or always in ask mode? | **Provider setting** (ask mode would stall on prompts nobody watches). |
| Q7 | Should the Providers env editor be excluded from undo because it can hold tokens? | **Yes, excluded.** |
| Q8 | In generation, should the reviewer only report, or also propose a full revision? | **Report + an optional revision**, applied only by the user's click. |
| Q9 | One AI job per kind per floor (workflow review, PRD review and generation can run side by side)? | **Yes.** |
| Q10 | M27.8 items are lead proposals: include both in M27? | **Yes, both** (small, no mockup). |

---

## 13. Build and run

As in [run.md](run.md). Spike or test builds use a private `CARGO_TARGET_DIR=target-m27-<task>` (deleted when done), with `C:\msys64\mingw64\bin` first in `PATH`. Never build into `target` while the app runs from it. Gates: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace -- --test-threads=1`. After Tester PASS and Reviewer MERGE-READY, run `powershell -File scripts\package.ps1` (with `CARGO_TARGET_DIR=app\target-pkg` if the app is running) for the portable ZIP and the Inno Setup installer.

Workflow: Planner (this) → Designer (`claude-opus-5-5`) → **user review gate** → Backend B0 + Frontend F0 → the rest in parallel (section 8) → Tester (`claude-sonnet-5-5`) → Reviewer (`claude-opus-5-5`) → Documentation (`claude-haiku-5-5`) → installer.
