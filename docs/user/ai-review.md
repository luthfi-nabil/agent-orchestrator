# AI review

Version 0.2.2 can review two kinds of document with an AI agent:

- a **workflow file** (`AGENTS.md`, `CLAUDE.md` or `.claude\CLAUDE.md`), from the Workflow editor;
- a **PRD**, from the PRD editor or from a row in the PRD list.

The review writes a report. It never changes your files.

## Start a review

1. Open the workflow file or the PRD, and click **Review with AI**. In the PRD list, use the same button on the PRD's row.
2. Pick a **Provider** and a **Model**. The lists come from **Providers**. The app remembers your last choice after a restart.
3. Click **Review**.

For a PRD with unsaved edits, the app asks which version to review:

- **Review saved version**: the file on disk.
- **Review my current draft**: the text in the editor, as it is now. This is the default when the editor has unsaved changes.

## Before a review starts

- If the provider is not logged in, or the model is not in its list, **Review** is disabled and the reason is shown. Sign in from **Providers** first.
- If a usage window of the provider is at 90% or more, a warning is shown.
- If a usage window is at 100%, the review is refused and the reset time is shown.
- If temps are switched off in **Guardrails**, the review is refused and the reason is shown. Turn temps on to run a review.
- If the temp limit is full, the review waits for a free slot and starts by itself. **Cancel** works while it waits.
- Only one PRD review runs at a time in a folder. A workflow review can run at the same time.

## While it runs

The review runs in a temporary agent. The panel shows **Running** with the elapsed time and a **Cancel** button.

- **Cancel** stops the temp and keeps the last report.
- A review that runs longer than 15 minutes stops with "Timed out".
- If the agent's process stops before it reports, the review shows "stopped before it reported".

**Close** returns to the editor. The review keeps running, and its strip stays in the editor toolbar with **Cancel** and **Show** (**Show review** in the workflow editor). Use that button to open the panel again.

If you close the app during a review, the next start shows **Interrupted**. Click **Run again** to start it again.

## Read the report

A report covers gaps, unclear or untestable requirements, missing acceptance criteria, conflicts with the board, risks and suggestions. A PRD report can also include a suggested rewrite.

- **Saved reports.** The last workflow report is kept in `.agentmonitor\workflow-review.json`. PRD reports are kept in `.agentmonitor\prds\reviews\`. The newest 10 reports per PRD are kept. The history list in the panel opens any of them.
- **Changed-file warning.** If a reviewed file changes while the review runs, the panel warns you and marks the report **stale**. The apply button is off for a stale report. Nothing is restored automatically. Check the file yourself.

## Use a suggested rewrite

A suggested rewrite is not applied to the file.

1. In a PRD review, click **Show changes** to see the diff, then **Load into editor as draft**. In a workflow review, click **Apply suggested rewrite to draft**.
2. The rewrite loads into the editor as an unsaved draft.
3. Read it, then save with the editor's normal save button (for a workflow, **Review and save**). The file changes only when you save.

If the editor has unsaved changes, the app asks you to confirm before it replaces them. **Undo suggested rewrite** takes the rewrite back out (Ctrl+Z works too).

A rewrite must be one complete block. If the AI's rewrite has a code block inside it, the brief asks for four or more backticks for the outer block. A rewrite that cannot be read as one complete block is refused with a reason.
