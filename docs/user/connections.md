# Connections (Telegram, Discord, Slack)

Use **Connections** to check project status and send prompts to your agents from direct messages on **Telegram**, **Discord**, or **Slack**.

## Before you connect

- **Direct messages only:** Bots ignore groups, channels, and other bots.
- **Keep your PC awake:** Agent Monitor must be running and your PC awake for bots to answer.
- **Windows Credential Manager:** In this version, bot tokens are saved in Windows Credential Manager. Other programs running under your same Windows account can read Credential Manager entries.
- **Platform visibility:** Telegram, Discord, and Slack servers can see project names, card titles, and agent answers sent through them. Telegram bot chats are not end-to-end encrypted.
- **Operator risk:** People with **Operator** access can send prompts to agents that skip permission checks.

## Setup

Open **Settings → Connections** (you can open it even when no project folder is open).

### 1. Create your bot or app
- **Telegram:** Message `@BotFather` and run `/newbot` to get a bot token. Remove any webhook and stop other pollers using the same token.
- **Discord:** Create an app in the Discord Developer Portal. Copy the **Application ID** and reset/copy the **Bot Token**. Install it with `bot` and `applications.commands` scopes, allow bot DMs, and leave privileged intents off.
- **Slack:** Create a Slack app for one workspace. Turn on **Socket Mode**, **Interactivity**, and **App Home → Messages Tab**. Give the app-level token `connections:write`, and give the bot token `commands`, `im:read`, `chat:write`, and `users:read`. Register `/am` and the slash commands, then install (or reinstall after any scope change).

### 2. Save, test, and discover your ID
1. Paste your credentials into the platform card and click **Test connection** (testing does not enable the bot).
2. Click **Save**, then click **Enable**.
3. Send `/help` to your bot in a **direct message**. Because the allow list starts empty, the bot replies with your **User ID**.

### 3. Add yourself under Manage access
1. Click **Manage access →** on the platform card.
2. Add your **User ID** (recommended). On Telegram you can also use **Username** (requires confirming the observed ID within 5 minutes) or **Phone** (share your own contact in DM, then confirm the ID).
3. Choose a role:
   - **View:** Read-only status commands.
   - **Operator:** Can also send prompts (`/send`, `/ask`, `/summary`, `/cancel`). Check **I accept this risk** before saving.
4. Pick **All open projects, including future ones** or select specific projects, then click **Save entry**.
5. Send `/help` in DM again to see your commands.

## Commands in DM

- **View:** `/projects`, `/use <number or name>`, `/agents`, `/agent <name>`, `/board`, `/limits`, `/usage`, `/queue <agent>`, `/help`.
- **Operator:** `/send <agent> <text>`, `/ask <text>`, `/summary`, `/cancel <item>`.
- **Slack collisions:** If another Slack app uses the same slash command name, use `/am <verb> <args>` (for example `/am help` or `/am status`).

When an agent replies to your prompt with the matching reply ID, the answer is sent back to your DM (attachments are listed by filename only, not uploaded).

## Replace, Disable all, and Remove

- **Replace:** Stages new credentials and disconnects the old session. Switching to a different bot or workspace clears the allow list.
- **Disable all:** Immediately disconnects all three platforms and sets them to **Off**. Prompts already in a local agent queue stay in the queue.
- **Remove:** Disconnects the platform and deletes saved tokens and access rules.
