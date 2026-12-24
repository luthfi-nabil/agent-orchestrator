# Undo and redo in text boxes

Version 0.2.2 adds undo and redo to the text boxes of the app.

## Keys

| Key | Action |
|---|---|
| **Ctrl+Z** | Undo in the focused text box. |
| **Ctrl+Y** or **Ctrl+Shift+Z** | Redo in the focused text box. |

Undo and redo work in the box that has focus. Each box keeps its own history. After you load an AI rewrite into a PRD or a workflow file, Ctrl+Z also takes the whole rewrite back, with or without a focused box. Anything you typed after loading it is undone first. The keys are also listed in the keyboard shortcut sheet under **Text boxes**.

This works in the text boxes of the app, for example the agent form, the PRD and workflow editors, the template builder, the board card fields, the composer and the chat box.

## How steps are grouped

- Typing in one box is grouped into steps. A new step starts after a short pause, after a cursor jump, or after a paste or a cut.
- A paste or a cut is one step on its own.
- Each box keeps up to 200 steps. The oldest steps are dropped first.
- Loading a file again, or sending a message, starts a new history for that box.

## What is not kept

- **Memory only.** Undo history is not saved to disk. It is gone when you close the app.
- **Cleared on close.** A folder tab's history is cleared when you close the tab. A dialog's history is cleared when the dialog closes, and a PRD's history is cleared when the PRD closes.
- **Secret fields have no undo.** The secret value on the Connections screen and the Providers environment editor do not keep history. Ctrl+Z does nothing in them.

## Terminals keep their keys

When an agent's terminal has focus, Ctrl+Z goes to the terminal, not to the app. Undo works again when you click into a text box.
