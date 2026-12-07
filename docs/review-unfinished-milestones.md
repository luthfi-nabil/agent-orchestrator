# Review of unfinished milestones

Reviewer (Fable), 2026-11-15. Read: `CLAUDE.md`, `docs\plan.md`, `docs\test-report-m4.md`, `docs\spike-providers.md` (token table), M5 mockup decisions (`design\index.html`), `design\ref\composer-reference.png`, `Progress\Orchestrator-2026-11-14.md`, and a skim of the crates to compare plan and code. No code, plan or spec was changed. M1 to M3 were not re-reviewed.

Each question (Q) is a decision only the user can make; the first option listed is the recommendation unless marked. Each revision (R) has a proposed fix. **24 questions in total.**

## 0. Across all unfinished milestones

**Status.** `plan.md` stops at Feature 15. Features 16 to 19 and the trust-dialog criterion of Feature 15 exist only as bullets in `CLAUDE.md`.

**Q1. Build order after milestone 5.** `CLAUDE.md` "Priority order" says Features 1-11 first (so automations, Feature 10, before the composer). The orchestrator's notes say composer (M6), inbox (M7), then automations (M8), hardening (M9).
- (a) Composer, inbox, automations, hardening. **Recommended:** Slack and webhooks fit naturally on top of the inbox, and the composer is used every day.
- (b) Automations first, as `CLAUDE.md` is written.
- (c) Missions, webhooks and secrets first; Slack after the inbox.

**Q2. Review gate for Features 16 and 17.** `CLAUDE.md` says no code before the user approves plan and mockups; the orchestrator's memory says 16 and 17 are approved in advance. Neither has a mockup yet.
- (a) Keep them approved in advance, but the user gets the mockups and the questions in this file before code starts. **Recommended.**
- (b) Fully approved in advance: the Designer's defaults stand.
- (c) Full gate, as for 18 and 19.

**Revisions**
- R0.1 **Plan is stale.** No tasks, owners, dependencies or criteria codes for Features 16-19; milestone table still says 6 = automations, 7 = hardening; `CLAUDE.md` Specs says "7 milestones". Fix: Planner adds milestones 6-11, criteria F15.6 and F16.1 to F19.x, and updates the Specs line before any M6 work.
- R0.2 **Trust dialog (Feature 15, added 2026-11-14) has no task or code (F15.6) and a lost-update risk.** `%USERPROFILE%\.claude.json` is rewritten by every running Claude Code session, including the agents of the app in use now. An atomic write does not stop two writers overwriting each other. Fix: read, merge only the one key, re-check the file's modified time just before the rename, retry on change, keep one backup; test against a fixture file, never the real one.
- R0.3 **Parked items have no home.** M2 R10-R12, M3-R3 to R11, L5, L6, L11, the "not built" mockup parts and every NOT TESTED row sit in five different files. Fix: one `docs\backlog.md` with item, source, owner and target milestone.
- R0.4 **Assumptions A1-A10 and B1-B8 are still "pending".** A6 (secret store), A7 (webhook reach) and A8 (Slack) decide Feature 10; see Q16, Q17 and R10.4. Fix: mark the rest "accepted by use" in plan section 1.
- R0.5 **Reviewer model.** `CLAUDE.md` says Reviewer is Fable 5.2; the orchestrator's next step says "M4 review (Opus)". Fix: follow `CLAUDE.md`, or change it.

## 1. Milestone 4: memory and skills (Features 6, 7)

**Status.** Built and tested: 14 PASS, 0 FAIL, 4 NOT TESTED, 306 tests green. Code review not done.

**Q3. Skills for providers other than Claude Code.** Today they are copied to `.claude\skills` and marked "Unverified"; nothing shows those CLIs read them.
- (a) Keep as is with the "Unverified" note; check each provider in hardening. **Recommended.**
- (b) Offer skills only on Claude Code agents until a provider is verified.
- (c) Spike each provider's own skill or rules folder now.

**Q4. Skill catalogue.** The mockup shows installing from a catalogue; only "install from a folder path" was built.
- (a) Drop the catalogue from version 1; add a folder picker. **Recommended.**
- (b) A local catalogue folder set in settings.

**Revisions**
- R4.1 **Blocker for sign-off: F7.1 is unproven where it matters.** No test shows Claude Code loads a skill from the agent folder when its working folder is elsewhere. Fix: one manual run (install a skill, ask the agent to list its skills). If it is not loaded, change where skills are installed or how the agent is launched.
- R4.2 **F6.3 never ran with a real agent.** Fix: one manual clear with real Claude Code before the review closes; record whether the summary lands inside 180 s.
- R4.3 **Clear silently skips the summary** when the queue is paused or full, so context is lost without a warning. Fix: paused queue: the dialog asks "clear without a summary?"; full queue: the summary prompt goes in ahead of the cap.
- R4.4 **Rules detection is too loose** (any heading containing "Rules" is pinned). Fix: match only the exact Rules heading text the app seeds.
- R4.5 **Clear dialog shows no progress** for up to 3 minutes and no "timed out" state. Fix: draw "waiting for summary (n s)" and the timed-out result, as in the mockup.
- R4.6 Skill size limits (500 files, 8 MB) and link skipping are tested in the core only. Fix: one engine-level test.

## 2. Milestone 5: guardrails and monitoring (Features 8, 11)

**Status.** Mockups done (`guardrails.html`, `fleet.html`, `event-log.html`) with 13 Designer defaults. No backend or frontend beyond the M1 temps switch and a partial event log.

**Q5. Budget period.** The Designer chose a daily token budget that resets at 00:00. The limit the user actually hits is Claude's 5-hour window.
- (a) Period is a setting: daily or rolling 5 hours; default 5 hours. **Recommended.**
- (b) Daily only (Designer default).
- (c) Also pause at a chosen % of the provider's own quota, if a spike shows the CLI reports it.

**Q6. Providers with no token figures** (Antigravity, Gemini, Codex, Cursor, custom: "n/a" in `spike-providers.md`). Budgets and the spend rule cannot see them.
- (a) A turn limit per period for those agents, plus a "not token-budgeted" badge. **Recommended.**
- (b) Accept: badge only, no limit.
- (c) Estimate tokens from terminal text, labelled as an estimate.

**Q7. What "constrain" does.** The plan says "message, read-only request", which an agent can ignore.
- (a) Message plus the app holds that agent's queue except items from the user and the orchestrator. **Recommended.**
- (b) Message only.
- (c) Restart the agent in the provider's read-only or plan mode.

**Q8. May guardrails pause or stop the orchestrator?** The Designer default pauses it on the floor budget.
- (a) Yes, with a banner and an "Ask me" entry so the user sees why the floor went quiet. **Recommended:** a looping orchestrator costs the most.
- (b) Pause on budget, but the breaker never goes past "constrain" for it.
- (c) Never.

**Revisions**
- R5.1 **Wrong dependency: "steer" cannot reach a looping agent.** The queue types only when the agent is idle; an agent stuck in a loop inside one turn is never idle, so the steer message waits forever. Fix: build the forced-delivery path ("deliver now") in M5-B01 and reuse it for the composer's Steer (Feature 16).
- R5.2 **"Tokens" is undefined.** If cached input is counted, one Claude turn at 285k context uses most of the 400 000 per-agent default. Fix: define the counted figure (output plus uncached input, or the CLI's own total) in plan section 6 and size the defaults from real numbers of one day.
- R5.3 **Loop and storm rules need tool name, input and error flag from hooks; only Claude Code has hooks.** Fix: state per rule which providers it covers; add one rule that works everywhere (same outbox message or same screen output repeated N times); confirm in a short spike which hook field marks a failed tool.
- R5.4 **Budget use must survive a restart**, or restarting the app is a way around the budget. Fix: `usage.json` per floor keyed by period; add a restart test.
- R5.5 **Four kinds of "paused"** (user paused the queue, failed delivery, budget, breaker stop) with no stated order. Fix: one pause record with a reason list; resuming one reason does not clear the others.
- R5.6 **F8.1 "overspending" and the ping-pong rule (L4) are not testable as written.** Fix: put the numeric defaults in the criteria; ping-pong counts only inside a time window and ignores `note`.
- R5.7 **`fleet.json` has no schema** and the orchestrator is not told it exists. Fix: list the fields in plan 2.5, write atomically, name the file in the generated `PROTOCOL.md`.
- R5.8 **Event log.** The mockup draws 19 kinds; the code has fewer; "keep 3 older files" is a Designer guess. Fix: one kind list in the plan; add value masking to the log writer now, because Feature 10 secrets depend on it.
- R5.9 Terminal polish (select, copy, search) has no criterion. Fix: add F11.3 or drop it from M5-F02.

## 3. Milestone 6: composer (Feature 16)

**Status.** `CLAUDE.md` bullets and one reference screenshot. No plan section, tasks, criteria codes or mockup. The queue item and the message format have no attachment or delivery-mode field.

**Q9. What Steer does when the agent is busy.**
- (a) Per provider: join the running turn where the CLI accepts typed input mid-turn, otherwise interrupt (Esc) and send. **Recommended**, after a spike per provider.
- (b) Always interrupt, then send.
- (c) Always type and press Enter, whatever the CLI does with it.

**Q10. May agents use Steer on each other?** The spec says agents "can send the same kinds of messages".
- (a) Only the user and the orchestrator; others are queued and logged. **Recommended:** agents interrupting agents is a loop risk.
- (b) Every agent.
- (c) Nobody but the user.

**Q11. Voice in the composer now or with the meeting recorder?** Both need microphone capture and the same transcription engine (Q21).
- (a) Ship the composer without voice; add voice with Feature 18. **Recommended:** keeps the high-priority milestone small.
- (b) Build voice and the transcription engine in this milestone.

**Q12. Push-to-talk shortcut** (reference: hold Ctrl+Alt+Space).
- (a) Works only while the app has focus. **Recommended.**
- (b) Global, also when another window is in front.

**Q13. How attachments are stored.**
- (a) Files and images are copied into the floor; a folder is passed as a path, not copied; copies are deleted with the message. **Recommended.**
- (b) Everything copied, with a size limit.
- (c) Everything passed as a path only.

**Revisions**
- R6.1 **Two input boxes.** The M2 Queue tab already has "add prompt"; plan B4 says keys in the terminal bypass the queue. Fix: the composer replaces the Queue tab's box; say so in the plan.
- R6.2 **Format change.** Fix: add `attachments` (kind, path, name, size) and `delivery` (idle or now) to message and queue item, with defaults so old `queue.json` files still load.
- R6.3 **Steer against the existing rules.** Fix: Steer is held while a permission prompt waits (F15.5), refused with a reason on a budget-paused agent, and gets its own delivery proof (F12.5). Spike first: what each CLI does with text typed mid-turn.
- R6.4 **"Images passed in the way the provider supports" cannot be tested.** In a pseudo-terminal every provider gets a path. Fix: criterion becomes "the agent can describe the attached image"; store attachments where the agent can read without a permission prompt.
- R6.5 **New dependencies not in the plan:** clipboard images (Iced's clipboard is text only), file drop, microphone. Fix: name the crates in the plan and keep audio behind a build feature.
- R6.6 The audio file is "kept as an attachment" but no agent can use audio. Fix: send the transcript text; keep the audio locally for the user.

## 4. Milestone 7: shared inbox (Feature 17)

**Status.** `CLAUDE.md` bullets only. Related code that exists: per-agent Messages tab, Ask me, a `user` sender id.

**Q14. What appears in the shared inbox.**
- (a) Only posts by the user and posts addressed to the user or the inbox. **Recommended:** stays readable.
- (b) Those plus every `done` report.
- (c) All agent-to-agent traffic, with a filter.

**Q15. Questions with no card.** The spec keeps card questions in sync with "Ask me" and is silent on the rest.
- (a) "Ask me" lists every open question, with or without a card. **Recommended.**
- (b) "Ask me" stays card-only.

**Revisions**
- R7.1 **Name clash.** "Inbox" already means each agent's `inbox\` folder, and `to: "inbox"` could be an agent's name. Fix: reserve `user`, `inbox`, `lead`, `all` as agent names; consider "Chat" as the screen name.
- R7.2 **Reuse, do not invent.** Fix: threads use the existing `in_reply_to`; tags come from `act` (inform = report, query = question, done = done); answers to card questions are stored on the card only (one source, same file lock as the M3 fixes) and shown in the thread from there.
- R7.3 **Wake rules are missing.** Fix: a post to `inbox` or `user` wakes no agent; a post to the whole floor asks for confirmation (it wakes every agent and costs tokens).
- R7.4 **"With markdown" is untestable.** Fix: list the supported subset (headings, lists, code, links, bold).
- R7.5 **Storage and growth.** Fix: append-only `chat\messages.jsonl`, a read marker file, paging in the list.
- R7.6 **Unread badge.** The tab bar already has an "unread" badge from M2. Fix: define what each badge counts.
- R7.7 **Design together with the composer:** the inbox input is the composer plus address chips. Fix: one mockup round for Features 16 and 17.
- R7.8 If Slack is built (Q16), a Slack request should appear as an inbox thread. Fix: plan Slack as a transport of the inbox, after this milestone.

## 5. Automations, connections (Feature 10) and hardening

**Status.** Tasks exist in the plan (old numbers M6, M7). No mockups, nothing built.

**Q16. Slack in version 1?** It needs the user to create a Slack app with two tokens.
- (a) Leave Slack for after version 1. **Recommended** unless the user works in Slack daily.
- (b) Socket mode, one channel per floor (plan default A8).

**Q17. Webhook reach.**
- (a) Local machine only; the user runs their own tunnel (plan default A7). **Recommended.**
- (b) A setting to listen on the local network.
- (c) A built-in tunnel helper.

**Q18. May agents add missions and webhooks themselves** (connection request files)?
- (a) Only the orchestrator, and each new one needs a yes from the user in "Ask me". **Recommended:** otherwise an agent can schedule itself forever.
- (b) Orchestrator only, no approval.
- (c) Any agent.

**Q19. A mission that was due while the app was closed.**
- (a) Skipped. **Recommended.**
- (b) Runs once at the next start.
- (c) A setting per mission.

**Q20. What "release" means.**
- (a) A portable folder with the program, Windows only. **Recommended.**
- (b) An installer.

**Revisions**
- R10.1 **Webhook text is untrusted and is typed into an agent.** Fix: wrap it as quoted data, limit size and rate, optional "hold for approval" per webhook, a time check on signed requests.
- R10.2 **No reply path for the caller.** Fix: return the card key at once; a status address reads the card.
- R10.3 **Missions against the queue and budgets.** Fix: skip a run while the previous run is still queued; hold missions on a budget-paused floor.
- R10.4 **Secrets.** Fix: store choice is A6 (Windows Credential Manager), state it as decided; warn when a secret name is on the stripped API-key list (Feature 13); state the limit that a command which prints its secret cannot be masked in the terminal; F10.3 test = value absent from the log, floor files and app output.
- R10.5 **Hardening is too thin** for what is parked (R0.3), and Codex, Cursor and part of Gemini are unverified. Fix: hardening tasks come from `backlog.md`; add a manual script with every installed CLI and plan its quota cost.

## 6. Meeting recorder (Feature 18)

**Status.** `CLAUDE.md` bullets, one open question for the Planner. No plan or mockup. User review gate kept.

**Q21. Transcription engine and what it must handle.** Needed from the user: meeting languages (Indonesian, English, mixed?) and whether the PC has a graphics card.
- (a) A local Whisper model, downloaded once, no key, nothing leaves the PC. **Recommended.** Mixed Indonesian needs a multilingual model of medium size or larger.
- (b) A subscription CLI that accepts audio files (Gemini CLI, unverified); audio leaves the PC.
- (c) Windows built-in speech recognition (weaker, language limits).

**Q22. Is screen video needed in the first version?** Video is the largest part of the work and of the disk use.
- (a) Audio, transcript and notes first; video as a second step. **Recommended.**
- (b) Video now through an `ffmpeg` the user installs.
- (c) Video now with Windows capture built into the app (most work).

**Q23. Who writes the notes, and may it change the board?**
- (a) A temp agent per meeting; it proposes cards in the `.md`, the user clicks to create them. **Recommended:** keeps the orchestrator's context clean.
- (b) The orchestrator.
- (c) Either, and it may create cards on its own.

**Revisions**
- R18.1 **"Agents' thinking" is untestable.** Fix: fixed sections in the `.md`: summary, decisions, action items with owner, links to cards, open questions, transcript with times.
- R18.2 **Speaker labels.** Fix: two labels, "You" (microphone) and "Others" (system audio); no per-speaker split in version 1.
- R18.3 **Where files go.** Fix: `<folder>\meetings\<date-time>\`; audio and video added to the git exclude file, the `.md` left visible.
- R18.4 **Crash and size.** Fix: a file format that survives a crash, a free-space check before start, long transcripts split before they go to an agent.
- R18.5 **Windows only** (system audio and window capture), against assumption A1. Fix: a separate crate behind a build feature; `run.md` lists the extra build tools.
- R18.6 Show a clear "recording" mark and a first-use note about telling the other people.
- R18.7 Split into 18a (audio, transcript, notes) and 18b (video).

## 7. Meeting assist (Feature 19)

**Status.** `CLAUDE.md` bullets only. User review gate kept.

**Q24. Realtime suggestions: source, cost and privacy of the overlay.** One hour at one check per minute is about 60 agent turns, a large share of a Claude Pro 5-hour window.
- (a) A dedicated assistant agent on a small model, checked every 60 s only when there is new speech, suggest-only, overlay hidden from screen sharing. **Recommended.**
- (b) Same, but the overlay is visible to people watching the shared screen.
- (c) No agent while the meeting runs: local matching of spoken words against card titles only (no tokens, far weaker).
- (d) The orchestrator does it and may act (move cards, message agents).

**Revisions**
- R19.1 **Depends on M5 (fleet file) and Feature 17 (inbox)** for "current work". Fix: schedule after both; say so in the plan.
- R19.2 **"After finished" duplicates Feature 18.** Fix: move it into Feature 18; Feature 19 is realtime only.
- R19.3 **Delay is unstated.** Local transcription lags 5 to 15 s and a suggestion 10 to 30 s more. Fix: criterion "a suggestion naming the card appears within 60 s of the sentence", tested with a recorded audio file in place of the microphone.
- R19.4 **Spike before mockups:** a second Iced window that is transparent, always on top and excluded from capture on Windows.
- R19.5 Transcription is local but the suggestions go to a cloud model. Fix: say so on the start dialog.

## Top 5, by importance

1. **The plan does not cover Features 16-19 or F15.6, and the build order is contradictory** (R0.1, Q1, Q2). Nothing after M5 can be tested against criteria until this is fixed.
2. **Forced delivery must come before the breaker** (R5.1). Without it "steer" never reaches a looping agent; the same piece is the composer's Steer (Q9).
3. **Budgets are undefined where it matters:** which tokens count, which period, and providers with no figures (R5.2, Q5, Q6). As drawn, guardrails protect Claude Code agents only.
4. **One transcription decision drives three features** (Q21, with Q11 and Q22): engine, languages, hardware, and whether video is in the first version.
5. **M4 cannot be signed off on tests alone:** skill loading and the clear summary were never run with a real agent (R4.1, R4.2). Both are short manual checks.
