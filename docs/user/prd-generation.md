# AI Assisted PRD Generation

**AI Assisted PRD Generation** writes a draft PRD for you. A writer agent writes it. An optional reviewer agent then checks it. You decide what happens to the draft.

Nothing becomes a PRD until you accept it. Agents do not see drafts.

## Write a draft

1. In the PRD list, click **✦ AI Assisted PRD Generation** in the header.
2. Type what you want in the large text box. The app needs this text before it can generate a draft.
3. Pick a **Template**: **Built-in**, **Blank**, or one of your custom templates. Its structure is sent to the writer.
4. Pick the **Writer** provider and model.
5. Pick the **Reviewer** provider and model, or **No review**. With **No review**, the draft is only written, not reviewed.
6. Click **Generate**.

The strip shows **Writing**, and then **Reviewing** when a reviewer is chosen. Each step runs in a temp agent. A writer can take 10 to 40 seconds just to start. The writer has 20 minutes and the reviewer has 15 minutes before they time out.

If the writer fails, no draft is kept and the text you typed stays in the form.

When the draft is finished, click **Open preview** on the same page to go straight to it. If the review was cancelled or failed, the button still opens the writer's draft.

## Find your drafts

Drafts are listed above the PRD list under **AI drafts**. Each one shows its template, the writer and the reviewer (or "no review"). Drafts are kept in `.agentmonitor\prds\drafts\`, the newest 10 only. They survive an app restart.

Click **Open preview** on a draft.

## The preview

The preview shows the draft text, and the review notes beside it. When the reviewer proposed a revision:

- **Apply reviewer's revision** makes the revision the preview text. It changes only this preview.
- **Show writer version** shows the original draft from the writer. The preview is marked "Changes only this preview."

If the draft was not reviewed, the preview says so.

## Decide what to do

| Button | What happens |
|---|---|
| **Accept…** | Asks for a title (suggested from the draft), an owner and a milestone. Then it clicks **Create PRD** and makes the next PRD number with the draft's sections and subsections. The draft folder is removed. |
| **Edit** | Opens the draft text in a plain text box in the preview. Your text is what **Accept…** saves. **Drop my edits** throws your edits away and goes back to the draft. |
| **Regenerate…** | Lets you add an optional instruction, then starts a new writer job. The old preview stays until the new one is ready. Then you choose which one to keep. |
| **Discard** | Asks first. Then the draft folder is removed. |

## Good to know

- **Edit is not the structured editor.** On a draft, Edit is one plain text box. After you accept, the PRD opens in the normal PRD editor.
- **Old drafts go.** Only the newest 10 drafts are kept.
