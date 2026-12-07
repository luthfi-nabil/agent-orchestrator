# Milestone 11 plan: meeting assist, Realtime (Feature 19)

Planner (Fable 5.2), 2026-11-16, card AMN-27. Same shape as `plan-m7.md` and `plan-m10.md`. Plan only: no code, no mockups. `plan.md` is not changed by this file; the pointers god should merge are in section 10.

Sources: `CLAUDE.md` (Features 18 and 19 with the user decisions of 2026-11-15, priority order), `plan.md` sections 2, 3.9, 3.10, 4, 5, 6, `plan-m7.md` (chat), `plan-m10.md` (all of it; section 2.12 "Shared parts" is the contract this plan builds on), the shared-parts proposal of worker-m10-plan (message `2026-11-15T16-38-54-301Z-d795fa`), `architecture.md`, `review-unfinished-milestones.md` section 7 (Q24, R19.1 to R19.5), the answer on card AMN-27, and a short read of the code (`am-app\src\main.rs`, `am-core\queue.rs`, `am-core\registry.rs`, `am-core\spawn.rs`, the `Cargo.toml` files).

**User review gate kept.** No code starts until the user has reviewed this plan and the mockups of M11-D01. Section 8 lists the open questions with a default each; section 9 is the short list the user must decide.

**Update 2026-11-18: spike M11-F01 is done (`spike-overlay.md`); the overlay claims below marked (unverified) are now verified or named as not run there. Update 2026-11-18: spike M11-B01 is done (`spike-live.md`): speech delay, memory and the assistant turn are measured on English; Indonesian and mixed speech are NOT RUN (no clip).** **Checked and not checked.** Read in the documentation on 2026-11-16, nothing built or run: the Iced 0.14.0 window module (`docs.rs`) and Microsoft's page for `SetWindowDisplayAffinity`. Every claim about speed, delay, transparency on this PC and what a screen share shows is marked *(unverified)* and is measured in the two spikes (M11-B01, M11-F01) before the rest is built.

**The other meeting milestone.** worker-m10-plan finished `plan-m10.md` before this plan was started and is archived, so nothing could be agreed in conversation. This plan accepts section 2.12 of `plan-m10.md` as written, answers its one open point (section 2.3 below) and asks for four small changes (section 2.13). They were also sent as a message.

## 1. Decisions this plan builds on

| Decision | Source |
|----------|--------|
| A choice at the start of a recording: **Realtime** or **After finished**. | `CLAUDE.md` Feature 19 |
| "After finished" (a summary when the recording stops) is built in milestone 10. Milestone 11 builds Realtime only. | Review R19.2; `plan-m10.md` 2.8 and 2.12 |
| Realtime: a dedicated assistant agent, suggest-only, that reads along when there is new speech. | Card AMN-27 (default of Q24 option a) |
| Cost is not a constraint: **no turn cap and no cost display** for realtime suggestions. The app is for private use. | User, 2026-11-15 (Q24) |
| The suggestions window can be hidden from screen sharing; this is a switch. | Card AMN-27 |
| Transcription is the local Whisper model of milestone 10, on the graphics card (NVIDIA RTX 4060, 8 GB video memory, 32 GB RAM). Speech is Indonesian, English and mixed. | User, 2026-11-15 (Q21) |
| Two speaker labels: **You** (microphone) and **Others** (system audio). | Review R18.2 |
| "Current work" comes from the board, the chat (shared inbox) and the fleet status, so this milestone comes after milestones 3, 5, 7 and 10. | Review R19.1 |
| A suggestion that names a card must appear within 60 seconds of the sentence; tested with a recorded sound file in place of the microphone. | Review R19.3 |
| A spike on the second window (transparent, always on top, hidden from capture) comes first. | Review R19.4 |
| The start dialog says that the meeting's text goes to a cloud model. | Review R19.5 |

Words used below. **Live pass**: transcription of the meeting while it runs. **Final pass**: the transcription milestone 10 makes after the stop; it replaces the live text. **Piece**: a stretch of one speaker's sound, cut at a pause, given to the speech model in one go. **Assistant**: the agent that reads along and writes suggestions. **Update**: one message the app types to the assistant with the new speech. **Suggestion**: one short line the assistant writes for the user. **Topic line**: one line that says what the meeting is about right now (the "live thinking"). **Panel**: the realtime view in the main window. **Overlay**: the separate always-on-top window.

## 2. Design

### 2.1 What already exists (after milestone 10)

- Milestone 10: the start dialog with the choice After finished or Realtime (Realtime shown as "comes with milestone 11"), the recording bar, the meeting folder and `meeting.json`, `transcript.jsonl` with a `pass` field, `am_media::AudioTap` (both sound tracks in pieces of about 0.5 seconds), `Speech` (one model for the app, jobs with a priority: voice input, live, final), `Chunker`, `FileSource` (a sound file in place of a device), the notes temp (it is told to read `suggestions.jsonl` when it exists), the summary panel.
- Board (`tasks.json`, `board.md`), fleet status (`fleet.json`, rewritten every 3 seconds), chat (`chat\posts.jsonl`, milestone 7).
- Temps started by the app itself on a user action (the notes temp of milestone 10), outside the "allow temps" switch.
- The queue: everything typed into an agent's terminal is a queue item, one per turn, delivered when the agent is idle. Sources today: `user`, `agent`, `app`, `automation`.
- The router refuses an unknown recipient; `user` and `inbox` are reserved addresses since milestone 7.
- The app is started with `iced::application`, which gives **one** window. Iced is pinned at 0.14.0. No second window exists anywhere.
- `windows-sys` 0.61 is already a dependency (of `am-term`).

### 2.2 The flow of a Realtime meeting

```
Start dialog           recording                                          stop
(Realtime chosen) -->  sound -> AudioTap -> live pass -> live text  --+-->  assistant torn down
                                              |                       |     final pass, notes, summary
                                              v                       |     (milestone 10, unchanged)
                       floor state -------> update (new speech + what changed on the floor)
                       (board, chat, fleet)   |  typed through the queue when the assistant is idle
                                              v
                                          assistant (an agent on this floor, a subscription CLI)
                                              |  writes one outbox file: "to": "meeting"
                                              v
                                    suggestions.jsonl  -->  panel (main window)  and  overlay (own window)
```

| Step | What happens | What the user sees |
|------|--------------|--------------------|
| Start | The recording starts as in milestone 10. At the same moment the assistant is started on this floor and given its brief with a digest of the floor (section 2.5). | The recording bar, and the panel: "Assistant starting". |
| Live text | Each speaker's sound is cut at pauses and transcribed while the meeting runs (section 2.3). | Lines appear in the panel a few seconds after they were said, marked You or Others. |
| Update | When there is new speech and the assistant is idle, the app types one update: the new lines, and what changed on the floor since the last update (section 2.6). | The panel says "Assistant is reading". |
| Suggestion | The assistant answers by writing one file. The app checks it and adds the suggestions (section 2.7). | New rows in the panel and the overlay; the topic line changes. |
| Stop | The live pass ends; the assistant is torn down; milestone 10 goes on: final pass, notes, summary. | The overlay closes. The summary also lists the suggestions the user pinned. |

Rules:
- The recording never depends on the assistant. If the assistant cannot start, stalls or is paused, the recording and the live text go on and the panel says why.
- Realtime can be chosen in both recording modes (video + audio, and audio only).
- After finished is unchanged: no live pass, no assistant, no panel, no `suggestions.jsonl`.
- One Realtime meeting at a time, because milestone 10 allows one recording per app.
- The assistant only suggests. It changes no card, messages no agent and writes no project file (section 2.7).
- A third choice inside Realtime, **Live transcript only**: the live text with no assistant. Nothing leaves the PC. It is the setting "Assistant: none" (section 2.10).

### 2.3 Live transcription (the live pass)

Built on milestone 10's parts; no second copy of capture or of the speech model.

| Topic | Rule |
|-------|------|
| Input | `AudioTap` of the running recording: both tracks, 16 kHz, pieces of about 0.5 seconds. The live pass does not read `audio.wav`. |
| Cutting | Each track goes through the `Chunker` in its streaming form (change C1, section 2.13): a piece ends at a pause of 0.5 seconds or more, or at 12 seconds. A piece shorter than 2 seconds is joined to the next one of the same track (short pieces get the language wrong more often *(English: not seen in 90 slices; Indonesian NOT RUN, M11-B01)*; the 3 s test also had 2.8 % word errors against 0.9 % at 6 s). A piece that reaches 12 s without a pause is cut at the quietest 0.1 s of its last 3 seconds (a cut at exactly 12 s lost a word in the spike) and the next piece starts 0.25 s earlier. A silent piece is never sent to the model. |
| Model | The same loaded model as the final pass (default `large-v3-turbo`), jobs with priority `live`: after voice input, before a final pass. One model in video memory, not two. |
| Language | The language setting of milestone 10 (default: Auto, Indonesian or English), decided per piece, so a meeting can change language from sentence to sentence. |
| Hint words | The hint list of milestone 10 (project name, agent names, open card titles, the user's words), plus the last line of the same speaker, so a sentence cut in two reads on *(benefit NOT RUN in M11-B01)*. |
| Delay | Target: a sentence shows as text within 15 seconds of its end, for 9 of 10 sentences *(measured in M11-B01, English, RTX 4060: 1.0 to 1.7 s, median 1.3 s after the end of a sentence when pieces end at a pause; up to 10 s for the first sentence of a 12 s piece in speech with no pause; the same with a video recording at the same time; M11-T02 repeats it)*. Text appears piece by piece, not word by word. |
| Echo | Without headphones the microphone hears the others. A `you` piece is held until the `others` pieces of the same seconds are done (at most 5 seconds) and dropped when it overlaps one in time and shares 80 % of its words (the rule of milestone 10, change C3). |
| Falling behind | When the speech model is busy and live pieces wait: waiting pieces of one track are joined (30 seconds at most). More than 20 seconds behind: the panel says "the live text is N seconds behind". More than 120 seconds behind: the oldest waiting pieces are skipped and a line `[not transcribed live; it is in the final transcript]` is shown. Sound is never lost: the recording and the final pass are not affected. |
| Graphics card | Realtime needs the speech model on the graphics card. When it runs on the processor, Realtime is offered only with the `small` model; otherwise the start dialog says why Realtime cannot be chosen. |
| Where it runs | On a helper thread of its own (reads the tap, cuts, queues the speech jobs, collects the results). The engine thread only polls it (`poll_live`), as `architecture.md` section 5 asks. |
| Mute | A muted microphone gives no `you` pieces; the panel shows "microphone muted". |

**Where the live text is saved (the open point of `plan-m10.md` 2.12).** In `transcript.jsonl`, as milestone 10 proposed: the live pass appends one line per segment with `"pass": "live"` while recording. After the stop, the final pass replaces the file in one step with `"pass": "final"` lines. So:
- A meeting that was cut off (app killed) already has a readable transcript before any repair.
- Nothing in this milestone points at a line number or a byte position of `transcript.jsonl`. A suggestion keeps the time (`t0`, `t1`) and a quote of what was heard, so it still reads right after the final pass has replaced the text.
- The live pass is the only writer while the state is `recording`; the final pass is the only writer after it. Never both.

### 2.4 The assistant

| Topic | Rule |
|-------|------|
| What it is | An agent named "Meeting assistant", started by the app on the floor of the meeting through the existing spawner, as a temp. Not in a worktree; working folder = the project folder. It runs in its own terminal on a subscription CLI, like every agent (Feature 13: no API key). |
| Provider and model | A setting (section 2.10). Default: the provider and model of that floor's orchestrator. A second, backup provider can be set (default: none). |
| Mark in the registry | New field `duty: "assist"` on the agent record (`serde(default)`: empty). It is what the rules below test; no code tests the agent's name. |
| Temps switch and cap | It is started by a user action (starting a Realtime recording), so the "allow temps" switch does not block it and it does not count towards the cap. The orchestrator's temps are not pushed out by a meeting. |
| No turn cap (Q24) | The number of updates is not limited. The assistant is never paused by the floor's token budget or by a per-agent budget, and the breaker's `loop`, `repeat` and `spend` rules do not apply to it (its job is many similar turns). The `storm` rule (many errors in a row) still applies: it stalls the assistant, section 2.9. |
| Not counted | Its tokens are not added to the floor budget, so no other agent is paused because a meeting ran. |
| No cost display (Q24) | The panel, the overlay and the settings show no tokens, no cost and no count of turns for the assistant. Its row in the agent list and in `fleet.json` is the same as any agent's (that is monitoring, Feature 1), marked with its duty. |
| Usage limit of the provider | This is not cost, it is the provider's own stop: when the CLI says the limit is reached, the assistant cannot answer. The panel then says "the assistant's provider has reached its usage limit, resets at HH:MM". With a backup provider set, a new assistant is started on it with a fresh brief. Before the start, the dialog shows one line when that provider's 5-hour or weekly window is already at 80 % or more. |
| Start checks | The login check and the brief-delivery check of Feature 15 run as for any agent. "Not logged in" or "brief unconfirmed" is shown in the panel with a "Start again" button; the recording goes on. |
| Brief | Written by the app (wording in `protocol.rs`): what the job is; the floor digest (section 2.5); the paths it may read for detail (`tasks.json`, `board.md`, `fleet.json`, `chat\posts.jsonl`, the agents' `handoff.md`), all read-only; the answer format (section 2.7); the rules: suggest only, never edit a file of the project or the floor, never message an agent, never start a temp, answer every update with at most one outbox file, write nothing when there is nothing useful to say, keep each line under 240 characters, write in the language the meeting is speaking. |
| Context fills up | A long meeting is hundreds of turns. When the assistant's context window passes 70 % (providers that report none: every 60 updates), the app clears it with the normal clear flow (Feature 6) and sends a fresh brief: a new digest, the last 3 minutes of live text and the suggestions already made, so it does not repeat itself. The panel shows "Assistant is catching up" for that time. |
| End | At the stop the assistant gets no further update; it is torn down when its turn in flight ends, or after 30 seconds. Its folder is kept like any temp's. |
| Notes | The notes of the meeting are still written by milestone 10's notes temp after the final pass. It reads `suggestions.jsonl`. The assistant does not write notes. |

### 2.5 What the assistant knows about the floor (the digest)

"Current work on this floor" is given to the assistant by the app, so that it is fast and can be tested. The assistant may open the files for more detail, but it does not have to.

The digest is plain text built by one pure function in `am-core` from data the engine already holds:

| Part | Content | Limit |
|------|---------|-------|
| Board | Every card that is `todo`, `doing` or `blocked`, and the cards moved to `done` in the last 14 days: key, title, status, assignee, the first 200 characters of the result or description, the open question if it has one. | 200 cards; older `done` cards are left out and the digest says how many |
| Plan board | `board.md` | first 3,000 characters |
| Agents | Each agent that is not archived: name, role, state (active, idle, paused, stopped), last tool, the card it is assigned to, pause reason. From the fleet status. | all |
| Chat | The newest 20 posts of the You box and the newest 20 Done reports: time, who, tag, first 300 characters. | 40 posts |
| Open questions | Every question waiting for the user (Ask me). | all |
| Meeting | Title, start time, who is "You". | |

Every update after that carries only **what changed** since the last update (section 2.6): a card created, moved or reassigned; an agent that changed state; a new post in the You box or a new Done report; a question asked or answered. This is how a card finished during the meeting reaches the assistant within one update.

The digest is also saved as `digest.md` in the assistant's own agent folder, so a tester can see what it was told.

### 2.6 Updates: when and what

The app types an update through the assistant's queue (source `app`, kind `meeting`). `architecture.md`: everything typed into a terminal is a queue item, one item per turn.

| Topic | Rule |
|-------|------|
| When (pace "Fast", default) | The assistant is idle, 10 seconds have passed since its last turn ended, there are at least 12 new words, and one of: the speakers have paused for 3 seconds; or 80 new words have gathered; or the oldest unsent word is 30 seconds old. |
| When (pace "Calm") | As above, but at most one update per 60 seconds (option a of Q24). |
| No pile-up | An update is created only at the moment the assistant can take it, and it holds everything not yet sent. So there is never more than one update waiting, and a slow assistant gets fewer, larger updates instead of a backlog. |
| Content | A header with the meeting time range; the new lines as `You: ...` and `Others: ...` in time order; then `Floor changes:` with the changes of section 2.5, or nothing. Cut at 6,000 characters; when more has gathered, the oldest part is replaced by one line naming the time range that was left out. |
| Nothing new | No new speech: no update, however long the silence. A floor change alone does not wake the assistant; it waits for the next speech. |
| The user asks | A small text box in the panel, "Ask the assistant" (for example "is the login page done?"). It is a normal user item in the assistant's queue; the answer comes back as a suggestion of kind `answer`. Text only. |
| Pause | "Pause suggestions" in the panel stops the updates; the live text goes on. "Resume" sends what gathered, cut as above. |
| Delay target | A suggestion that names a card appears within 60 seconds of the end of the sentence, for 9 of 10 test sentences (R19.3) *(measured in M11-B01: 8 to 20 s from speech to suggestion on Sonnet 5.5, up to 30 s in speech with no pause; M11-T02 repeats it)*. The budget: 15 seconds to text (1.3 s measured), up to 13 seconds to the update, the rest for the assistant's turn (median 5.7 s measured). |

### 2.7 Suggestions: how they come back and what they hold

The assistant answers through the file protocol, like every agent. One outbox file per turn:

```json
{ "to": "meeting", "act": "inform", "work": "<meeting id>",
  "topic": "Planning next week's release; checking which cards are still open.",
  "suggestions": [
    { "kind": "info", "text": "AMN-12 (login page) is already done: Backend finished it on 14 Nov. No need to check it.",
      "cards": ["AMN-12"], "agents": ["backend"], "quote": "we still have to check the login page" }
  ] }
```

| Topic | Rule |
|-------|------|
| Address | `meeting` is a new reserved address (added to the reserved names of milestone 7). The router gives the file to the assist module; no agent is woken; the file goes to `outbox\.sent\`. |
| Kinds | `info` (a fact from the floor that answers what was said: "already done", "Tester is on it"), `suggest` (something to say or ask in the meeting), `warn` (what was said does not match the floor: "AMN-9 is blocked, it cannot ship Friday"), `action` (a follow-up to keep for the notes), `answer` (the reply to "Ask the assistant"). |
| Checks by the app | Unknown kind: `info`. Text longer than 240 characters: cut with "…". More than 5 suggestions in one file: the first 5. A card key that is not on the board, or an agent id that is not on the floor: removed from `cards` or `agents` (the text stays) and counted. Empty text: dropped. A file that is not valid JSON goes to `outbox\.failed\` with the reason, as today. |
| Doubles | A suggestion whose text, or whose kind and cards, equals one shown in the last 5 minutes is not shown again; it is counted. |
| Topic line | `topic` (160 characters at most) replaces the line at the top of the panel and the overlay. This is the "live thinking" of Feature 19, made into one visible, testable line per turn. |
| Suggest-only, enforced | The assistant's outbox files to any other address (an agent, `user`, `broadcast`) are refused and go to `outbox\.failed\` ("the meeting assistant may only write to the meeting"). Spawn requests and agent requests from it are refused. The brief forbids editing files; a test checks that `tasks.json` and `board.md` are the same before and after a meeting (as F18.7b does for the notes temp). |
| What the user can do | Per suggestion: **Pin** (kept for the summary), **Dismiss**, **Copy**, and a click on a card key opens that card. "Clear all" dismisses what is shown. |
| After the meeting | The page of a past meeting has a "Suggestions" part: every suggestion with its time; a click shows the transcript at that time. Pinned ones are listed in the summary panel of milestone 10 under "Kept from the live suggestions". |

### 2.8 On-disk files

In the meeting folder of milestone 10 (`<project folder>\meetings\<date_time>_<title>\`):

```
transcript.jsonl    while recording: lines with "pass": "live", appended by the live pass (section 2.3)
suggestions.jsonl   Realtime only; append-only; written by the app only (the name milestone 10 reserved)
meeting.json        milestone 10's file; this milestone adds the block "live"
```

`suggestions.jsonl`, one object per line, four line types:

```json
{ "type": "suggestion", "seq": 7, "time": "<ISO 8601>", "t": 754.2, "turn": 12,
  "kind": "info | suggest | warn | action | answer", "text": "...",
  "cards": ["AMN-12"], "agents": ["backend"], "quote": "...", "t0": 741.0, "t1": 749.5 }
{ "type": "topic", "time": "<ISO>", "t": 754.2, "turn": 12, "text": "..." }
{ "type": "mark", "seq": 7, "state": "pinned | dismissed | new", "time": "<ISO>" }
{ "type": "turn", "turn": 12, "t0": 741.0, "t1": 752.8, "sentAt": "<ISO>", "answeredAt": "<ISO or null>", "words": 64, "changes": 1, "dropped": 0 }
```

- `t` is seconds from the start of the recording, when the suggestion arrived. `t0` and `t1` are the time range of the speech of that update. `quote` is what the assistant says it reacted to.
- A `mark` line records the user's Pin or Dismiss, so the file stays append-only (the same idea as the `close` lines of the chat).
- A `turn` line is written for each update. It is what the Tester measures the delay with. It holds no tokens and no cost.
- A half-written last line (crash while appending) is skipped at load, as in the chat.

`meeting.json` gains (every field with a default, so a meeting made by milestone 10 loads unchanged):

```json
"live": { "assistant": "<agent id or null>", "provider": "claude", "model": "<model id>", "pace": "fast | calm",
          "state": "none | running | stalled | ended", "segments": 412, "suggestions": 23,
          "maxBehindSeconds": 9, "skippedSeconds": 0, "hiddenFromCapture": true }
```

Under `<project folder>\.agentmonitor\`: nothing new except the assistant's own agent folder (as any temp), with `digest.md` in it.

Machine-wide:
- `%APPDATA%\AgentMonitor\media.json` (milestone 10's file) gains the group `assist` (section 2.10).
- `app.json` gains `overlay`: `{ "detached": false, "x": 0, "y": 0, "width": 380, "height": 260, "locked": false }`, kept with `serde(default)`.

### 2.9 What can go wrong while the meeting runs

| State of the assistant | When | What the panel says and offers |
|------------------------|------|--------------------------------|
| `starting` | From the start until the brief is proven delivered | "Assistant starting" |
| `listening` | Idle, waiting for new speech | nothing, or "Listening" |
| `reading` | A turn is in flight | "Assistant is reading" |
| `catching-up` | The context refresh of section 2.4 | "Assistant is catching up" |
| `paused` | The user pressed "Pause suggestions" | "Suggestions paused", "Resume" |
| `stalled` | Not logged in; brief unconfirmed; the process ended; a permission prompt is waiting; no answer for 3 minutes; the `storm` rule; the provider's usage limit | The reason in one line, "Start again", and for the usage limit the reset time. With a backup provider it is started by itself, once. |
| `off` | "Live transcript only", or After finished | nothing |

In every state the recording, the recording bar and the live text go on.

### 2.10 Settings

A new group "Meeting assistant" on milestone 10's "Recording and speech" screen (`media.json`, group `assist`, every field with a default):

| Setting | Default |
|---------|---------|
| At the start of a recording, propose | After finished (the last choice is remembered) |
| Assistant: provider and model, or "None: live transcript only" | the floor's orchestrator |
| Backup provider and model | none |
| Pace: Fast (reads along at every pause) or Calm (once a minute) | Fast |
| Kinds shown: info, suggest, warn, action | all |
| Hide the suggestions window from screen sharing and recordings | off (user, 2026-11-16) |
| Hide the whole Agent Monitor window from screen sharing while a Realtime meeting runs | off |
| Suggestions window: see-through level (40 to 100 %) | 85 % |
| Suggestions window: how many suggestions it shows (1 to 8) | 4 |
| Suggestions window: also show the last line of live text | off |
| Suggestions window: open by itself when a Realtime recording starts | off |

No setting for a turn cap, a budget or a cost limit exists, by decision.

### 2.11 The views

**The panel (main window).** While a Realtime meeting records, the page of that meeting (`Screen::Meeting(id)` of milestone 10) shows the panel instead of "recording":

- left: the live text, newest at the bottom, with times, You and Others in the two colours of milestone 10, a language mark when the language changes, the "behind" and "muted" notes;
- right: the topic line, then the suggestions newest first, each with its kind mark, time, text, card keys as links, Pin, Dismiss, Copy; the state line of section 2.9; "Pause suggestions"; the "Ask the assistant" box; "Detach".

On every other screen the recording bar of milestone 10 gains one chip: "3 new suggestions" (the count since the user last looked). A click opens the panel. The bar also carries "Detach".

**The overlay (its own window).** A small window that stays above all other windows, also when Agent Monitor is not the active app:

| Topic | Rule |
|-------|------|
| Content | A red dot with the meeting time; the topic line; the newest suggestions (4 by default), newest on top; optionally the last line of live text. Per suggestion: Pin and Dismiss. Buttons: Attach back (closes the window), Lock, the see-through slider. No text box. |
| Look | No title bar and no border. The background is see-through at the chosen level; the text and the marks are not see-through, with a dark backing behind each row so they stay readable over a bright screen. |
| Move and size | Dragged by its body, sized by a corner grip. Place and size are remembered across restarts. A saved place that is on no screen any more is reset to the top right of the screen of the main window. |
| Focus | A new suggestion never takes the keyboard focus and makes no sound. The window is not in the taskbar. *(Spike M11-F01, 2026-11-18: verified, with two build steps: open it hidden, set the capture switch, show it, then set `WS_EX_NOACTIVATE`; and set that flag again whenever Iced's window code has rewritten the window styles, which it does on show and on Lock. See `spike-overlay.md` section 4.)* |
| Lock | "Lock" lets mouse clicks pass through the window to the app below it (so it can sit over a slide). It is unlocked from the panel or the recording bar in the main window. |
| Hidden from screen sharing | With the switch on (default off, user 2026-11-16), Windows is told to leave this window out of every screen capture (`SetWindowDisplayAffinity` with `WDA_EXCLUDEFROMCAPTURE`, Windows 10 version 2004 and later, per Microsoft's documentation). The people in a call that shares the whole screen do not see it, and it is not in the app's own video recording. A small mark on the overlay shows whether it is hidden. |
| Hiding and see-through together | *Verified by spike M11-F01 (2026-11-18): they combine.* With the switch on, the see-through overlay is absent from the app's recorder (Windows Graphics Capture and DXGI Desktop Duplication), GDI screen capture and ffmpeg `ddagrab`; it stays see-through. No solid fallback is built. Teams, Google Meet, the snipping tool, Game Bar and OBS were not run (manual test M11-T03). |
| Detach and attach | "Detach" opens it; closing it or "Attach back" returns to the panel only. The panel in the main window keeps working while the overlay is open (it has the full list). |
| End | When the recording stops, the overlay shows "Meeting ended" for 5 seconds and closes. Closing the main window closes it. |
| Limits | It does not show above a game or video that runs in exclusive full screen. One overlay for the app. |

**How a second window is built.** Iced 0.14 opens more windows only when the app is started with `iced::daemon` instead of `iced::application` (documented: `daemon`, `window::open`, `window::close`, a `view` that is given the window's id). The window settings that are needed are all documented fields or functions of 0.14: `transparent`, `decorations`, `level` (always on top), `position`, `size`, `exit_on_close_request`, `window::drag`, `window::drag_resize`, `window::enable_mouse_passthrough`, `window::raw_id` (gives the Windows handle for the capture switch; spike M11-F01 used it instead of `window::run`), `Settings::visible` and `platform_specific.skip_taskbar`. So one task (M11-F02) moves the app's start to `daemon` with the main window behaving exactly as today, before the overlay is built on it. **Spike M11-F01 (2026-11-18, `spike-overlay.md`) ran all of it on Windows 11 with this PC's graphics driver: every setting behaves as documented.** One more fact for F02: the `daemon`'s `style` function is shared by all windows (it gets no window id), so it returns a transparent background and the main window's root view paints its own solid background.

### 2.12 Libraries

No new crate is needed. Versions are the ones the workspace already pins.

| Crate | Version | Licence | Used for | Windows | Checked |
|-------|---------|---------|----------|---------|---------|
| `iced` | 0.14.0 (pinned) | MIT | `daemon` (several windows), `window::open` and `close`, window settings `transparent`, `decorations`, `level`, `window::drag`, `drag_resize`, `enable_mouse_passthrough`, `window::run` for the window handle | Yes | The functions and fields exist in the 0.14.0 documentation (read 2026-11-16). Behaviour on Windows 11 (see-through drawing, focus, taskbar): verified in M11-F01; winit rewrites window styles, see `spike-overlay.md` section 4 |
| `windows-sys` | 0.61 (already used by `am-term`) | MIT or Apache-2.0 | One call: `SetWindowDisplayAffinity` (features `Win32_Foundation`, `Win32_UI_WindowsAndMessaging`; also used for `WS_EX_NOACTIVATE` and the style check) | Windows only; the code is behind `cfg(windows)` | Microsoft's documentation read: top-level window of the same process, `WDA_EXCLUDEFROMCAPTURE` since Windows 10 version 2004. With a see-through window: verified in M11-F01 (works) |
| `am-media` with `whisper-rs`, `cpal` | as `plan-m10.md` 2.11 | as there | The live pass uses milestone 10's `Speech`, `Chunker`, `AudioTap`, `FileSource` | as there | as there |

Not used, and why: a second speech model or a streaming speech library (one model in 8 GB of video memory is safer, and Whisper on short pieces is fast enough *(confirmed in M11-B01: a 3 to 12 s piece takes 0.4 to 0.8 s; one model plus two states is 3.1 GiB; the second state costs 418 MiB and is not needed because `Speech` runs one job at a time)*); a cloud speech or "realtime" voice service (decision Q21); a web view for the overlay (Iced draws it); a system-wide hotkey crate (no global shortcut in version 1).

### 2.13 Shared parts with milestone 10

Accepted as written in `plan-m10.md` 2.12: the meeting folder and `meeting.json`; `transcript.jsonl` and the replace after the stop; the reserved `suggestions.jsonl`; the start dialog and `MeetingStart { title, mode, assist, source, notes }`; `AudioTap`, `Speech`, `Chunker`, `FileSource`; the engine modules `meeting.rs` and `media.rs`; the events; the event log group "meeting"; the codes.

Answer to its open point: live lines go into `transcript.jsonl` with `"pass": "live"` (section 2.3). The live pass of this milestone creates the segments, appends the lines and sends `MeetingEvent::Segment`; milestone 10 defines the types.

Four changes asked of milestone 10 (each small; none changes a file format):

| # | Change | Why | If milestone 10 is already built without it |
|---|--------|-----|---------------------------------------------|
| C1 | `Chunker` in a streaming form: sound is pushed in as it comes and finished pieces come out, with the longest piece and the shortest pause as parameters (final pass: 30 s; live: 12 s and 0.5 s). The final pass is the same code fed a whole track. | The live pass cannot wait for the end of the track. | M11-B03 adds the streaming form inside `am-media` |
| C2 | `Speech`: waiting jobs of one priority can be cancelled, and the seconds of sound waiting can be read. | At the stop the waiting live pieces are dropped so the final pass starts at once; the "behind" note needs the number. | M11-B03 adds both |
| C3 | The clean-up rules of `plan-m10.md` 2.6 (no-speech, repeats, echo doubles) are functions that take segments, not a step hidden inside the final pass. | The live pass applies the same rules piece by piece. | M11-B03 moves them |
| C4 | The spike M10-B01 (c) also measures live pieces transcribed **while a video recording runs** (the video encoder and the speech model share the graphics card), and the video memory used by both. | It decides whether Realtime with video is possible on 8 GB. | **Measured in M11-B01: Realtime with 1080p30 video at the same time works (video 27.2 fps, live delay and model time unchanged); video memory 2.8 GiB with the model; whether the encoder used the card is unverified** |

This milestone adds, without touching milestone 10's meaning: the `live` block in `meeting.json`; `MeetingView.assist: Option<AssistView>`; the group `assist` in `media.json`; the event kinds of section 2.14; the enabled Realtime choice with two more lines in the start dialog (which provider gets the text; the limit note).

### 2.14 Commands, events, views

All in `am-engine\src\api.rs`.

| Item | Shape |
|------|-------|
| `EngineCommand::MeetingStart { .., assist: Realtime }` | Milestone 10's command; this milestone makes Realtime start the live pass and the assistant |
| `EngineCommand::AssistMark { meeting, seq, state }` | Pin, dismiss or restore one suggestion; `AssistClear { meeting }` dismisses all shown |
| `EngineCommand::AssistAsk { meeting, text }` | The "Ask the assistant" box |
| `EngineCommand::AssistPause { on }`, `AssistRestart` | Pause or resume the updates; start a new assistant after a stall |
| `EngineCommand::MediaSet(MediaSettings)` | Milestone 10's command; `MediaSettings` gains `assist: AssistSettings` |
| `EngineEvent::Meeting(MeetingEvent::Segment(SegmentView))` | Milestone 10's event, sent by the live pass |
| `EngineEvent::Assist(AssistEvent)` | `State(AssistView)`, `Suggestion(SuggestionView)`, `Topic { text, t }`, `Marked { seq, state }`, `Behind { seconds }`, `Refused { reason }` |
| `AssistView` (on `MeetingView.assist`) | state, reason, reset time, agent id, count of new suggestions, seconds behind, hidden-from-capture flag. No tokens, no cost, no turn count. |
| `MeetingDetail` (milestone 10) | gains `suggestions: Vec<SuggestionView>` and the last topic, for a past meeting |
| Queue item | source `app`, new kind `meeting` (`serde(default)`), shown in the assistant's queue as "meeting update" |
| Agent record | `duty: "assist"`; `AgentView` carries it so the UI can mark the row |
| Event log (group "meeting") | `assist-start` (agent, provider, model), `assist-stop`, `assist-suggestion` (seq, kind, cards; never the text), `assist-stalled` (reason), `assist-refresh`, `live-behind` (seconds) |

Opening, closing, moving and hiding the overlay are UI matters: no engine command. The overlay draws from the same events as the panel.

### 2.15 Where the code goes

`architecture.md` sections 1, 4 and 7. Nothing is added to `floor.rs`, `app.rs`, `engine_backend.rs` or `fake.rs` beyond one call each.

| Crate | New or changed |
|-------|----------------|
| `am-core` | New `assist.rs`: the four line types of `suggestions.jsonl`, the outbox fields `topic` and `suggestions` with their checks, the doubles rule, the digest text, the "what changed" text, the update text and its cut, the "when to send" rule as a pure function, `AssistSettings`; unit tests beside it. `meeting.rs` (milestone 10): the `live` block. `media.rs`: the `assist` group. `registry.rs`: `duty`, the reserved name `meeting`. `queue.rs`: item kind `meeting`. `eventlog.rs`: the kinds. |
| `am-media` | The streaming `Chunker`, job cancel and waiting seconds, clean-up rules as functions (C1 to C3), when milestone 10 did not deliver them. |
| `am-engine` | New `live.rs`: `struct LivePass` (the helper thread, `poll_live`, the echo hold, the behind rule, appending live lines, the `Segment` event). New `assist.rs`: `struct Assist` owned by `Floor`, holding the `LivePass` and all state of this feature: start and teardown of the assistant, the digest and the floor snapshot, the send rule, the queue item, taking in an outbox file, the suggestions store and marks, stall detection, the context refresh, the backup provider. One-line calls from: `router.rs` (address `meeting`; refusing the assistant's other mail), `budget.rs` and `breaker.rs` (the `duty` exemptions), `spawner.rs` (not counted in the cap), `meeting.rs` (start and stop hooks), `Floor::tick` (`assist.tick()`), `Floor::handle` (the commands). `protocol.rs`: the brief and update wording. With the `media` feature off, Realtime is refused with "built without recording". |
| `am-app` | `main.rs`: start with `iced::daemon` (M11-F02). New `overlay.rs` (open, close, place, lock, the capture switch through `win.rs`), `win.rs` (the one Windows call, `cfg(windows)`), `screens\assist.rs` (the panel), `screens\overlay.rs` (the overlay's view), `app\update\assist.rs`, `fake_assist.rs` (demo data: a scripted meeting, no rules). Changes of a few lines in milestone 10's `screens\meetings.rs` (Realtime enabled in the dialog), `screens\meeting.rs` (panel while recording, Suggestions part, pinned in the summary), `screens\recbar.rs` (chip, Detach), `screens\media.rs` (settings group). |

Threads added: one live-pass helper thread per Realtime recording. It talks to the engine through channels only.

## 3. Tasks

Owners: DES Designer, BE Backend Developer, FE Frontend Developer, TST Tester. 17 tasks. Criteria codes are in section 5. Nothing starts before the user review gate (plan and mockups). This milestone needs milestones 3 (board), 5 (fleet status), 7 (chat) and 10 (recorder) to be built first (R19.1).

| ID | Owner | Task | Criteria |
|----|-------|------|----------|
| M11-D01 | DES | Mockups listed in section 4: new `design\meeting-live.html` (the panel in every state) and `design\overlay.html` (the overlay and its variants), changes to milestone 10's `meetings.html` (Realtime enabled in the start dialog, the chip on the recording bar, Suggestions part and pinned suggestions on a past meeting) and `media-settings.html` (the "Meeting assistant" group), `index.html`. Goes to the user for review with this plan. | F19.1-F19.7 |
| M11-B01 | BE | Spike, first task after the gate, beside M11-F01. Throw-away programs under `crates\am-media\examples\` and a hand-driven agent; report in `docs\spike-live.md`. (a) Live pieces of 2 to 12 seconds on the graphics card: time per piece, delay from the end of a sentence to its text, with and without a video recording running, video memory used (C4). (b) Accuracy of 12 second pieces against 30 second pieces on Indonesian, English and switching speech; how often a short piece gets the language wrong. (c) One assistant turn on Claude Code and on one other installed provider with a digest of 100 cards: seconds per turn, the whole delay from sentence to suggestion, how fast the context fills, and how much of the provider's usage window one hour of meeting takes (reported for the user; it is not made into a cap). Ends with a yes or no per unverified claim of section 2 and the changes to this plan. Needs milestone 10's M10-B01 result, or does its speech part itself. | F19.2a, F19.3a, risks 1-4 |
| M11-F01 | FE | Spike, first task after the gate, beside M11-B01. A throw-away two-window program on Iced 0.14 `daemon`; report in `docs\spike-overlay.md`. On this PC (Windows 11): a window with no border that is see-through, always on top and not in the taskbar; text drawn solid on it; `SetWindowDisplayAffinity` on it, checked against the app's own capture library, a Teams or Google Meet share of the whole screen, and the Windows snipping tool; the same on a solid window; clicks passing through when locked; dragging and sizing; that a redraw does not take the focus; two screens with different scaling; what happens above a full-screen app. Ends with a yes or no per claim of section 2.11 and the fallback chosen. | F19.4b-F19.4g, F19.7a, risks 5-7 |
| M11-B02 | BE | Formats in `am-core`: `assist.rs` (line types, outbox fields and checks, doubles rule, digest, changes, update text, send rule, settings), the `live` block, the `assist` settings group, `duty`, the reserved name `meeting`, queue item kind `meeting`, event kinds, the shapes in `api.rs`. Unit tests: every file loads with missing fields; a meeting and a `media.json` written by milestone 10 load unchanged; the send rule with a table of cases; the cuts; the checks with broken input; the digest limits. Can run beside the spikes. | F19.3g, F19.3h, F19.8c |
| M11-B03 | BE | Live pass: the streaming `Chunker`, job cancel, waiting seconds and the clean-up functions in `am-media` (C1 to C3, only what milestone 10 did not deliver); `am-engine\live.rs` (`LivePass`: helper thread, pieces of both tracks, hint words, the echo hold, the behind rule and the skip, live lines appended to `transcript.jsonl`, `Segment` events, stop and cancel at the end of the recording, mute). Flow test with `FileSource` and a fake speech worker. After M11-B01, M11-B02. | F19.2a-F19.2f |
| M11-B04 | BE | The assistant's life in `am-engine\assist.rs`: started with a Realtime recording through the spawner (outside the temps switch and cap), the brief with the digest and `digest.md`, login and brief checks, the `duty` exemptions in `budget.rs` and `breaker.rs`, tokens not counted to the floor, stall detection with each reason, "Start again", the context refresh, the usage-limit state and the backup provider, teardown at the stop, "Assistant: none". After M11-B02; beside M11-B03. | F19.1c, F19.6a-F19.6d, F19.8a, F19.8b |
| M11-B05 | BE | Updates: the floor snapshot and "what changed" from the board, fleet and chat; the send rule for Fast and Calm; the one update as a queue item of kind `meeting`; the 6,000 character cut; `AssistPause`; `AssistAsk`; the `turn` lines. After M11-B03, M11-B04. | F19.3a-F19.3e, F19.3i |
| M11-B06 | BE | Taking in suggestions: the router address `meeting`, the checks, doubles, `suggestions.jsonl`, the topic, marks (`AssistMark`, `AssistClear`), events and views, `MeetingDetail.suggestions`, pinned suggestions for the summary, refusing every other message, spawn request and agent request of the assistant, the `live` block of `meeting.json`, the event kinds, the "Talking to the meeting" part of the assistant's brief. After M11-B04; beside M11-B05. | F19.3f-F19.3h, F19.5b, F19.5c, F19.8d |
| M11-B07 | BE | Build and docs: Realtime refused with the reason when the `media` feature is off; `run.md`; `architecture.md` (rows for `live` and `assist`, the overlay boundary); file headers. Last backend task. | F19.8e |
| M11-F02 | FE | The app starts with `iced::daemon`: the main window is opened at start and behaves exactly as today (title, theme, size, the close questions of milestone 10, tabs restored); the `view` and the window events take the window's id. No overlay yet. The Tester runs the UI state tests and a manual pass of every screen after this task, before anything is built on it. After M11-F01. | F19.4h |
| M11-F03 | FE | Start dialog and settings: Realtime can be chosen (with its two lines: which provider gets the meeting's text, and the note when that provider's usage window is at 80 % or more), the reasons it cannot be chosen, the last choice remembered; the "Meeting assistant" group of section 2.10 on the settings screen. Against `fake_assist.rs` first. After M11-D01 is approved; needs the M11-B02 shapes. | F19.1a-F19.1d, F19.6b, F19.7c |
| M11-F04 | FE | The panel (`screens\assist.rs`): live text with times, speakers, language marks, "behind" and "muted" notes, automatic scrolling that stops when the user scrolls up; the topic line; suggestions with kind marks, card links, Pin, Dismiss, Copy, "Clear all"; the state line with "Start again" and "Resume"; "Pause suggestions"; the "Ask the assistant" box; the chip and "Detach" on the recording bar. After M11-F03. | F19.2a, F19.2b, F19.3e, F19.3i, F19.4a, F19.8a |
| M11-F05 | FE | The overlay (`overlay.rs`, `win.rs`, `screens\overlay.rs`): open and close, the view, see-through level, drag, size, place remembered and reset when off screen, Lock, the capture switch and its mark, the fallback the spike chose, never taking the focus, "Meeting ended" and closing, opening by itself when the setting says so. After M11-F02, M11-F04. | F19.4b-F19.4h, F19.7a, F19.7b |
| M11-F06 | FE | Past meetings: the Suggestions part of a meeting's page (list with times; a click shows the transcript at that time), "Kept from the live suggestions" in the summary panel, the duty mark on the assistant's agent row. After M11-F04; needs the M11-B06 shapes. | F19.5b |
| M11-T01 | TST | Automatic tests, one or more per lettered criterion that needs no hardware: the `am-core\assist.rs` unit tests; `am-engine\tests\assist_flow.rs` with `FileSource`, a fake speech worker and the fake provider (start, live lines, the update on the send rule, a suggestion file taken in, checks and doubles, marks, the refusals, exemptions from budget and breaker, the stall reasons, refresh, backup provider, teardown, After finished starts nothing, old files); UI state tests on `fake_assist.rs`. Follows each finished backend task. | F19.1-F19.8 |
| M11-T02 | TST | Delay and quality on this PC with the real model, the graphics card and a real CLI (a marked test, run by hand; report the usage window used): three recorded test meetings of 10 minutes played through `FileSource` (Indonesian, English, switching), each with sentences that name cards of a prepared board. Measured from the `turn` lines: sentence to text, sentence to suggestion, the share of the card sentences that got a correct suggestion, wrong or invented suggestions, with and without a video recording. One run of 60 minutes for the context refresh and to show nothing caps the updates. Report: `docs\test-report-m11.md` with numbers. After M11-B06. | F19.2a, F19.3a-F19.3d, F19.6a |
| M11-T03 | TST | Manual run with real devices, last: a 20 minute Realtime call (Teams or Google Meet) with a second device as the other side: the overlay above the call, seen on this PC and not on the other side while the whole screen is shared, and not in the app's own video; the switch off shows it; Lock; two screens; detaching, attaching, restart with the place kept; the assistant logged out; the provider at its usage limit (or simulated); the app's other tabs used during the meeting; an After finished meeting for comparison. | F19.4, F19.5, F19.7, F19.8a |

Order and what runs in parallel:

```
user approves plan + mockups (M11-D01 is drawn before the gate)        milestone 10: M10-B05, M10-B06 done
   |                                                                          |
   +-- M11-B01 spike (BE) --+-- plan corrected from both spike reports -------+
   +-- M11-F01 spike (FE) --+
   +-- M11-B02 formats (BE)
                              M11-B03 live pass --+-- M11-B05 updates ------+
                              M11-B04 assistant --+-- M11-B06 suggestions --+-- M11-B07
   M11-F02 daemon (after F01; Tester pass) -----------------------+
   M11-F03 dialog + settings (after B02 shapes) -- M11-F04 panel -+-- M11-F05 overlay
                                                                  +-- M11-F06 past meetings (needs B06 shapes)
   M11-T01 behind each backend task -- M11-T02 (after B06) -- M11-T03 last
```

- The two spikes can go to two developers at once. M11-B02 needs no spike result.
- M11-B03 and M11-B04 touch different files and can run side by side; so can M11-B05 and M11-B06.
- A useful first slice, if the work must stop early: M11-B01 to B06 with M11-F03 and F04 give Realtime in the main window (live text and suggestions in the panel). The overlay (M11-F01, F02, F05) adds to it without changing it.
- M11-F02 changes how the whole app starts. It is its own task with its own Tester pass so that a fault in it is found before the overlay hides it.
- The Frontend Developer builds every view against `fake_assist.rs` while the backend runs (`architecture.md` section 7).
- After the Tester: Reviewer, then Documentation. Quota rule of `CLAUDE.md`: check the usage windows before every dispatch. M11-T02 and M11-T03 run a real assistant for about 2 hours in total and use a real share of a usage window; plan them right after a reset.

## 4. Mockup work for the Designer (M11-D01)

Own look, the tokens of `styles.css`, on top of milestone 10's `meetings.html` and `media-settings.html`. These mockups go to the user with this plan.

`design\meeting-live.html` (new; data in `design\mock-assist.js`)
1. The panel while a Realtime meeting records: live text on the left (times, **You** and **Others** in milestone 10's two colours, a language mark, newest at the bottom), suggestions on the right, the recording bar above.
2. The topic line and how it changes.
3. One suggestion row for each kind (info, suggest, warn, action, answer): the mark, time, text, card keys as links, Pin, Dismiss, Copy; the pinned look; "Clear all".
4. The state line in every state of section 2.9: starting; listening; reading; catching up; paused with "Resume"; stalled for each reason with "Start again" (not logged in, brief unconfirmed, stopped answering, permission prompt, usage limit with the reset time, backup provider taking over).
5. Notes in the live text: "the live text is 25 seconds behind", "[not transcribed live; it is in the final transcript]", "microphone muted".
6. "Ask the assistant": the box, a question on its way, the answer row.
7. "Live transcript only" (no assistant): the right side says so in one line.
8. Empty states: nothing said yet; no suggestion yet.
9. The recording bar on another screen with the chip "3 new suggestions" and "Detach".
10. No tokens, no cost and no count of turns anywhere on this page.

`design\overlay.html` (new)
1. The overlay over a picture of a desktop with a slide: default (85 % see-through level, 4 suggestions), and at 40 % and 100 %.
2. Its parts: the red dot with the time, the topic line, suggestion rows with Pin and Dismiss, the hidden-from-sharing mark, Attach back, Lock, the see-through slider.
3. Locked (clicks pass through): how it looks, and where it is unlocked in the main window.
4. With the last line of live text shown.
5. The fallback: a solid background when hiding and see-through cannot be combined.
6. Small and large sizes; the corner grip; a long suggestion that wraps.
7. "Meeting ended".
8. A picture of what the other people in the call see: the shared screen without the overlay.

`design\meetings.html` (milestone 10's file)
1. Start dialog: Realtime can be chosen; under it the line "the meeting's text is sent to <provider> for the suggestions; the sound is not"; the note when the provider's usage window is at 80 % or more; the variants where Realtime cannot be chosen (no graphics card with a large model; speech model not downloaded; built without recording).
2. A past meeting: the "Suggestions" part with times; the summary panel with "Kept from the live suggestions".

`design\media-settings.html` (milestone 10's file)
1. The "Meeting assistant" group with every row of section 2.10; the choice "None: live transcript only"; the note under the hide switch on what it does and does not hide.

`design\index.html`
1. Links to the two new files and the list of defaults chosen.

## 5. Acceptance criteria

F19.1 to F19.5 map one to one to the bullets of Feature 19 in `CLAUDE.md` (F19.4 is the window bullet; F19.5 is "After finished", built in milestone 10 as F18.8 and checked again here). F19.6 is the user's decision on cost, F19.7 privacy (R19.5 and the capture switch), F19.8 robustness, formats and build. The Tester reports pass or fail per letter, with the measured number where one is asked. Numbers are defaults.

| Code | Criterion | Milestone |
|------|-----------|-----------|
| F19.1 | A choice when starting a recording: Realtime or After finished (detail: F19.1a-F19.1d) | 11 |
| F19.2 | Realtime transcribes as the meeting runs (detail: F19.2a-F19.2f) | 11 |
| F19.3 | Realtime shows live thinking and suggestions based on the current work on this floor, using the board, the inbox and the agents' state (detail: F19.3a-F19.3i) | 11 |
| F19.4 | The suggestions show in the current window and can be detached into a separate, always-on-top transparent window (detail: F19.4a-F19.4h) | 11 |
| F19.5 | After finished: no live view; when the recording stops a summary is shown and saved (detail: F19.5a-F19.5c) | 10, checked in 11 |
| F19.6 | No turn cap and no cost display for realtime suggestions (detail: F19.6a-F19.6d) | 11 |
| F19.7 | What leaves the PC is stated, and the suggestions window can be hidden from screen sharing (detail: F19.7a-F19.7d) | 11 |
| F19.8 | The meeting survives a failing assistant; old files load; events are logged; the app builds without the feature (detail: F19.8a-F19.8e) | 11 |

| Code | Check |
|------|-------|
| F19.1a | The start dialog offers After finished and Realtime, in both recording modes; the last choice is the one proposed next time |
| F19.1b | With Realtime chosen the dialog names the provider that gets the meeting's text, and `meeting.json` holds `assist: "realtime"` and the `live` block |
| F19.1c | With the assistant set to "None: live transcript only", a Realtime meeting shows live text and starts no agent |
| F19.1d | Realtime cannot be chosen, with the reason shown, when the speech model is missing, when the model would run on the processor and is not `small`, or when the app was built without recording |
| F19.2a | Played through `FileSource`, the text of a sentence shows in the panel within 15 seconds of its end for 9 of 10 sentences (the measured delay is reported; the target is confirmed or changed after the spike) |
| F19.2b | Each live line carries its time and "You" or "Others"; a clip that switches between Indonesian and English shows each piece in its own language |
| F19.2c | While recording, `transcript.jsonl` gains lines with `pass: "live"`; after the stop it holds only `pass: "final"` lines, and the past meeting still shows every suggestion with its time and quote |
| F19.2d | With the speech model held busy, the panel says how far the live text is behind; above 120 seconds the oldest pieces are skipped with a visible line; `audio.wav` and the final transcript are complete |
| F19.2e | Five minutes of silence on both tracks give no live line and no update to the assistant |
| F19.2f | The app is killed during a Realtime meeting: after milestone 10's repair, the live lines written so far are readable and `suggestions.jsonl` loads (a half last line is skipped) |
| F19.3a | A test clip says "we still need to check <the title of a card that is done>": a suggestion that names that card's key and says it is done appears within 60 seconds of the end of the sentence, for 9 of 10 such sentences (the measured delay and share are reported) |
| F19.3b | A clip asks who is working on a card: the suggestion names the assigned agent and its state (active, idle, paused) as in the fleet status |
| F19.3c | A clip asks about work whose Done report is in the chat: the suggestion says it was reported done and by whom |
| F19.3d | A card is moved to done while the meeting runs; a sentence about it afterwards gets a suggestion that says it is done (the change reached the assistant in an update) |
| F19.3e | The topic line is shown at the top of the panel and the overlay and changes when the assistant sends a new one |
| F19.3f | After a Realtime meeting `tasks.json` and `board.md` are the same as before; a message, a spawn request or an agent request written by the assistant to anything but `meeting` is refused with a reason and reaches nobody |
| F19.3g | Every suggestion shown has a kind, a time and at most 240 characters; a card key that is not on the board is not drawn as a link; at most 5 suggestions are taken from one answer |
| F19.3h | The same suggestion sent twice within 5 minutes is shown once |
| F19.3i | A question typed into "Ask the assistant" gets a row of kind `answer`; Pin, Dismiss and "Pause suggestions" work, and a pause stops the updates while the live text goes on |
| F19.4a | During a Realtime meeting the suggestions are in the main window on the meeting's page, and the recording bar on every other screen shows the count of new ones |
| F19.4b | "Detach" opens a second window with the suggestions; it stays above other apps' windows, also while another app is the active one |
| F19.4c | The window has no title bar; the screen behind it shows through at the chosen level, and the text stays readable over a white and over a dark background (or, if the spike chose it, the stated fallback) |
| F19.4d | The window can be moved and sized; after an app restart it opens at the same place and size; a saved place that is off every screen is reset |
| F19.4e | A new suggestion arriving in the overlay does not take the keyboard focus from the app the user is typing in |
| F19.4f | "Attach back" or closing the overlay returns to the panel only; when the recording stops the overlay closes by itself |
| F19.4g | With Lock on, a click on the overlay reaches the window below it; it is unlocked from the main window |
| F19.4h | While the overlay is open the main window works as before: tabs switch, other screens open, and closing the main window closes the overlay with the usual question about the recording. After the move to several windows every screen of the app behaves as before (the UI test suite and a manual pass) |
| F19.5a | A meeting started with After finished starts no assistant, writes no live line and no `suggestions.jsonl`, shows no panel, and ends with the summary of F18.8a |
| F19.5b | A Realtime meeting also ends with that summary; the suggestions the user pinned are listed in it, and all suggestions are on the meeting's page |
| F19.5c | The notes temp of a Realtime meeting is given `suggestions.jsonl` to read |
| F19.6a | In a 60 minute test meeting with continuous speech the assistant is never paused or stopped by a token budget (floor or agent), by the breaker's `loop`, `repeat` or `spend` rules, or by the temps switch or cap, and updates keep being sent to the end (the number sent is reported, not limited) |
| F19.6b | The panel, the overlay, the start dialog and the "Meeting assistant" settings show no tokens, no cost and no count of turns |
| F19.6c | The assistant's tokens are not added to the floor budget: with a floor budget that the assistant alone would pass, no other agent is paused |
| F19.6d | When the provider reports its usage limit, the panel says so with the reset time and the recording and live text go on; with a backup provider set, a new assistant starts on it once, by itself |
| F19.7a | With "hide from screen sharing" on, the overlay is not in a video the app itself records of the whole screen, and not visible to the other side of a Teams or Google Meet call that shares the whole screen (manual check) |
| F19.7b | With the switch off it is visible in both; the mark on the overlay shows which is the case |
| F19.7c | The start dialog states that the text of the meeting goes to the assistant's provider and that the sound does not |
| F19.7d | With the assistant set to "None", a Realtime meeting runs to the end with the network unplugged |
| F19.8a | The assistant not logged in, its brief unconfirmed, its process ended, a permission prompt waiting, or no answer for 3 minutes: the panel names the reason and offers "Start again"; the recording and the live text never stop |
| F19.8b | When the assistant's context passes 70 % it is cleared and briefed again; suggestions go on after it, and none of the earlier ones is shown a second time |
| F19.8c | A `meeting.json`, `media.json`, `app.json`, `queue.json` and `registry.json` written before milestone 11 load unchanged; a past meeting with no `suggestions.jsonl` shows an empty Suggestions part |
| F19.8d | The log holds `assist-start`, `assist-stop`, `assist-suggestion`, `assist-stalled`, `assist-refresh`, `live-behind` with the fields of section 2.14; no transcript text and no suggestion text is in the log |
| F19.8e | Built with the `media` feature off, the app starts, every other screen works and Realtime is not offered |

## 6. Risks

| # | Risk | Effect | Handling |
|---|------|--------|----------|
| 1 | The whole delay (speech to text, then the assistant's turn) is longer than 60 seconds | Suggestions arrive after the talk has moved on | Spike M11-B01 measures each part before the build; the digest is given to the assistant so it need not open files; short lines; a faster model is one setting away; the target is restated from the measured numbers |
| 2 | Live transcription while video is recorded overloads the graphics card or its 8 GB of memory | Live text falls behind, or the video stutters | Measured in the spike (C4); one model for live and final; the behind rule never harms the recording; if it does not fit, Realtime with video uses a smaller model or is offered for audio-only meetings, decided from the spike report |
| 3 | Short live pieces are less exact, and Indonesian is mistaken for Malay more often | The assistant reacts to wrong words | Pieces of at least 2 seconds; hint words; the two-language limit; the final pass replaces the live text for the record; the brief tells the assistant the text is rough and to stay silent when unsure |
| 4 | The assistant invents a fact ("AMN-12 is done" when it is not) or floods the user with remarks | Wrong decisions in a meeting; noise | Card keys and agent ids are checked against the floor; a quote is asked for each suggestion; at most 5 per answer; doubles removed; Dismiss and Pause; M11-T02 counts wrong and invented suggestions and reports them |
| 5 | A see-through window does not draw correctly with Iced 0.14 on Windows, or cannot be both see-through and hidden from capture | The overlay is not as drawn | **Closed by spike M11-F01 (2026-11-18): it draws, and see-through combines with hiding.** The solid-background fallback is dropped; the mockup's fallback variant is no longer needed |
| 6 | Hiding from capture does not work in a meeting app the user has (it is the meeting app that decides how it captures) | Other people see the suggestions | Spike M11-F01 tested four capture paths (all exclude the window); no meeting app was run, so M11-T03 checks real apps; a mark on the overlay; the settings text says hiding is a Windows function and is not a promise for every app (Microsoft's documentation says the same) |
| 7 | Moving the app to several windows (`daemon`) breaks something in the main window | Faults in screens that worked | Its own task (M11-F02) with a Tester pass before anything is built on it; the overlay can be left out and Realtime still works in the panel |
| 8 | The assistant uses up the provider's usage window during a long meeting | The assistant stops; other agents on that provider stop too | Not a cost matter but a real stop: measured and told to the user in the spike report; the 80 % note in the start dialog; the backup provider; pace "Calm"; a question for the user (U2, U3) |
| 9 | Exempting the assistant from budgets and the breaker lets a looping assistant run on | Wasted usage window | The `storm` rule and the 3 minute no-answer rule still stall it; updates are sent only on new speech, so with no speech there is no turn; it ends with the meeting |
| 10 | The assistant edits a file or messages agents although told not to | Unwanted changes on the floor | Everything it sends is refused by the router except to `meeting`; requests refused; the brief; the test F19.3f; a file edit by a CLI cannot be blocked by the app for every provider, which is said in the plan and checked in the test |
| 11 | The meeting's text goes to a cloud model | The user chose "nothing leaves the PC" for transcription | Said in the start dialog (R19.5); "None: live transcript only" keeps everything local; the sound never leaves |
| 12 | The assistant's context fills in a long meeting | It slows down, or the CLI compacts on its own and forgets its rules | The refresh at 70 % with a fresh brief; tested in the 60 minute run |
| 13 | Milestone 10 is built differently from its plan's section 2.12 | Rework in the live pass | The four changes are small and each has a "if already built" answer (section 2.13); M11-B03 starts with a read of milestone 10's code |
| 14 | The live pass and the final pass both write `transcript.jsonl` | A damaged transcript | One writer per state: live while `recording`, final after; the live helper thread is stopped and joined before the state changes |
| 15 | The overlay distracts, or covers what the user needs | The feature is switched off | Small by default, see-through, Lock, 4 rows, no sound, no focus; off by default (the user detaches it) |
| 16 | The Claude usage windows fill during the build or the manual tests | Work stops half way | Quota check before each dispatch; progress files; the two real-assistant tests are planned right after a reset |

## 7. What is not in milestone 11

- "After finished" itself, the notes and the summary (milestone 10; only checked here).
- Text that appears word by word; it appears piece by piece.
- The assistant acting: moving cards, messaging agents, starting temps, creating cards (it suggests only; cards are proposed by the notes after the meeting).
- Spoken suggestions, sounds or Windows notifications.
- Translating the meeting; telling apart more than "You" and "Others".
- A text box or a shortcut in the overlay; a system-wide shortcut to show or hide it.
- More than one overlay; an overlay above exclusive full-screen apps.
- A second, smaller speech model for the live pass.
- A cap, a budget or a cost view for the assistant (by decision).
- Realtime from a sound file the user picks (it exists for tests only).
- Windows 10 testing, macOS and Linux.

## 8. Open questions for the user

Written for a reader who does not program. Each has a recommended default; the default is what gets built unless the user says otherwise at the review.

| # | Question | Why it matters | Recommended default |
|---|----------|----------------|---------------------|
| U1 | In Realtime the **text** of the meeting (not the sound) is sent, a few sentences at a time, to an AI agent so it can make suggestions. Is that all right? | You chose "nothing leaves the PC" for transcription. Suggestions by an agent cannot stay fully local. | Yes, stated in the start dialog; "Live transcript only" is there for meetings where nothing may leave the PC |
| U2 | Which AI should the assistant use? It answers about once every 20 to 30 seconds of talk, so one hour can be 100 or more short turns. | You said cost does not matter. But a subscription has a usage limit (on Claude Pro: per 5 hours and per week). A long meeting can use up a large part of it, and the agents building your project share that limit. The first test will measure how much. | The same provider and model as the orchestrator of that folder, changeable in the settings; the start dialog warns when that provider is already at 80 % of a limit |
| U3 | Do you want a backup AI for the assistant, used when the first one reaches its usage limit in the middle of a meeting? | Without one, suggestions stop until the limit resets; the recording and the live text go on. | None at first; you can set one in the settings (for example Antigravity) |
| U4 | How often should the assistant read along: at every pause in the talk (fast, more turns), or once a minute (calm, fewer turns)? | Speed of suggestions against use of the subscription's limit. | Fast, as cost is not a constraint; Calm is one setting away |
| U5 | Should the suggestions window be hidden from screen sharing by default? | When you share your whole screen, the others would see what the assistant tells you. | Yes, hidden by default, with a switch |
| U6 | If Windows cannot make that window both see-through and hidden from sharing (the first test will show), which matters more? | You may have to pick one. | Hidden matters more: the window gets a solid background while hiding is on |
| U7 | When you share your whole screen, the Agent Monitor main window (with the live text and suggestions) is visible to the others like any app. Should the whole app also be hidden from sharing during a Realtime meeting? | Privacy against being able to show your board on purpose. | No; it is a setting you can switch on |
| U8 | May the assistant do things on its own during a meeting (move a card, message an agent), or only suggest? | Safety: it works from rough live text. | Only suggest. Cards are proposed in the notes after the meeting and created by your click |
| U9 | Should the suggestions window open by itself when a Realtime recording starts? | Convenience against a window appearing over your work. | No; you press "Detach". A setting changes it |
| U10 | In what language should the suggestions be written? | Your meetings mix Indonesian and English. | The language the meeting is speaking at that moment |
| U11 | The live text appears a few seconds after a sentence, a whole sentence at a time, not word by word. The exact text is made again after the meeting. Is that enough? | Word-by-word text needs a different, heavier method. | Yes |
| U12 | To measure the delay and the quality, the Tester needs three short recordings of meeting-like talk that name some of your cards (Indonesian, English, mixed, about 10 minutes each). Will you record them, or should the Tester make them with a text-to-speech voice? | Real voices test the real thing; made-up voices are easier to get. | The Tester makes them; you judge the real thing in your own test meeting |
| U13 | May the two technical tests (small throw-away programs: one for the delay, one for the see-through window) run while you are still reviewing the mockups? | They would tell you what is possible before you decide, and they change no product code. | No, they wait for your approval like all other work, unless you say otherwise (the same answer as U14 of the milestone 10 plan) |

## 9. What the user must decide

Before any work starts:

1. **Approve this plan and the mockups** (M11-D01), or say what to change.
2. **U1: may the meeting's text go to an AI agent during the meeting?** Recommended: yes, stated in the start dialog, with "Live transcript only" as the local choice.
3. **U2 and U3: which AI runs the assistant, and a backup?** Recommended: the orchestrator's; no backup at first. Know that a long meeting can use a large part of your subscription's usage limit.
4. **U5 and U6: hide the suggestions window from screen sharing, and prefer hidden over see-through if both are not possible?** Recommended: yes to both.
5. **U8: suggest only?** Recommended: yes.
6. **U13: may the two technical tests run before your review is finished?** Recommended: no.

Everything else in section 8 can be left to its default and changed later in the settings.

## 10. Pointers for `plan.md` and `CLAUDE.md` (for god to merge)

- `plan.md` 2.1: no new crate. `am-app` gains the feature `Win32_UI_WindowsAndMessaging` of `windows-sys` (one call, `cfg(windows)`). `am-app` starts with `iced::daemon` from milestone 11 on.
- `plan.md` 2.2: module rows `live` (the live pass on milestone 10's `AudioTap`, `Speech`, `Chunker`) and `assist` (`struct Assist` owned by `Floor`: the assistant agent, updates, suggestions); milestone 11; `plan-m11.md`.
- `plan.md` 2.3: screens "Meeting live: panel" (`meeting-live.html`) and "Suggestions overlay: second window" (`overlay.html`), milestone 11.
- `plan.md` 2.4: `suggestions.jsonl` in the meeting folder; live lines in `transcript.jsonl`; the `live` block of `meeting.json`; `media.json` group `assist`; `app.json` key `overlay`.
- `plan.md` 2.5: agent record field `duty`; reserved address and name `meeting`; queue item kind `meeting`; outbox fields `topic` and `suggestions` (only for `to: "meeting"`).
- `plan.md` 3.9 event log, group "meeting": `assist-start`, `assist-stop`, `assist-suggestion`, `assist-stalled`, `assist-refresh`, `live-behind`. Budgets and breaker: an agent with `duty: "assist"` is exempt from token budgets and from the `loop`, `repeat` and `spend` rules, and is not counted to the floor budget.
- `plan.md` section 4, row 11: "planned in `plan-m11.md`"; section 5 "Milestones 10 and 11": pointer to sections 3 and 4 of this file; section 6: F19.1 to F19.8 from section 5; section 7: the rows of section 6 here; section 8: the hand-off below.
- `plan-m10.md` 2.12: the open point is answered (live lines in `transcript.jsonl`); changes C1 to C4 of section 2.13 here go into M10-B05 (C1 to C3) and M10-B01 (C4).
- `CLAUDE.md` Specs: "Milestone 11 plan: `app\docs\plan-m11.md` (user review gate)"; Feature 19: "After finished" is built in milestone 10; Realtime is milestone 11.
- `run.md` and `architecture.md`: updated by M11-B07, not now.

Hand-off (user review gate first; milestones 3, 5, 7 and 10 built first):
- Designer: M11-D01 (section 4), then the user reviews the plan and the mockups.
- Backend Developer: M11-B01 (spike) and M11-B02; then M11-B03 and B04; then B05 and B06; B07 last.
- Frontend Developer: M11-F01 (spike); then M11-F02 (with a Tester pass); M11-F03 after the gate and the M11-B02 shapes; then F04; then F05 and F06.
- Tester: M11-T01 behind each backend task and after M11-F02; M11-T02 after M11-B06; M11-T03 last.


## 11. User decisions (2026-11-16)

- U1: yes, text may go to an AI agent during a Realtime meeting; stated in the start dialog; a "Live transcript only" choice keeps everything local.
- U2/U3: the user picks the assistant AI per meeting in the start dialog, with a default configuration preselected (default: the orchestrator engine and model, editable in settings).
- U8: suggest only; the assistant never moves cards or messages agents.
- U5/U6: the user did not select hiding the overlay from screen sharing: keep it as a switch, default OFF (overlay visible when sharing); see-through stays.
- U13: spikes wait until the user review is finished.
- Other questions: planner defaults.
