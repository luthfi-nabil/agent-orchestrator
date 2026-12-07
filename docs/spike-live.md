# Spike report M11-B01: live transcription and the assistant (card AMN-27)

Author: Backend Developer temp `worker-m11-speech-spike`, 2026-11-18. Program: `crates/am-media/examples/live_spike.rs` (modes `stream`, `sweep`, `lang`, `dual`; throw-away; new file only, nothing under `src` was changed). Progress: `Progress/Backend-Developer-M11-spike-2026-11-18.md`. Plan row: `plan-m11.md` M11-B01 (the plan names the report `spike-assist.md`; this file replaces that name).

Test PC: Windows 11, RTX 4060 (8 GB), `large-v3-turbo` (`ggml-large-v3-turbo.bin`) through `am-media`'s `Speech` + `WhisperBackend` + `SileroVad`, built with `--features whisper,vulkan -j 1`, `CARGO_TARGET_DIR=D:\t\am11` (recipe of `spike-media.md` 3.2; the build worked first time, 8 min 47 s). Test clip: `spike\tts_en.wav`, 41.2 s of English text to speech (10 sentences, short pauses). A second clip, `nopause.wav` (31.9 s), was made from it with `ffmpeg silenceremove` so that speech never pauses (tests the 12 s cut). **No Indonesian or mixed clip exists: all Indonesian and mixed results are NOT RUN.** Text to speech is clean, quiet-room speech: real meetings with crosstalk and a microphone will be worse **(unverified)**.

## 1. Verdict per unverified claim

| Claim (plan-m11 section) | Result |
|---|---|
| Delay: a sentence is text within 15 s of its end, 9 of 10 (2.3, 2.4) | **Confirmed with large margin, English.** Pieces cut at a 0.5 s pause: speech end to text 1.0 to 1.7 s (median 1.29 s, 10 of 10 under 15 s). Speech without any pause (12 s cap): the last sentence of a piece 0.7 to 1.3 s, but the first sentence of a 12 s piece waits for the piece: up to 10.3 s (p90 7.5 s); still 11 of 11 under 15 s. |
| Whisper on short pieces is fast enough, one model (2.12) | **Confirmed.** A piece of 3 to 12 s takes 0.4 to 0.8 s on the card (about 15 to 25 times real time). |
| One model in 8 GB with final and live together (C4) | **Confirmed.** Model 1.5 GiB + 0.4 GiB per extra state; model plus two states 3155 MiB (Vulkan figure incl. 768 MiB used by other programs). |
| Realtime while a video recording runs (C4, risk 2) | **Works, no measurable harm.** Capture at 1080p30 (`capture_spike`, 75 s) at the same time: video 27.2 fps (same as alone, 26.9), longest gap 1025 ms (alone 589 ms; the two piece switches 526 and 548 ms, as before); live delay median 1.29 s (alone 1.27 s); model run 0.52 s (alone 0.50). Whether the encoder used the graphics card is still **unverified**. |
| Short pieces get the language wrong more often (2.3, risk 3) | **English: not seen. Indonesian: NOT RUN.** 0 wrong of 90 slices of 0.5 to 3 s (the clip has no stretch of speech over 4.6 s, so 5, 8, 12 s slices have 0 samples). Whisper's English probability was at least 0.85 for 0.5 s slices, at least 0.94 from 2 s. This does not test the claim that matters (Indonesian taken for Malay or English). Keep the 2 s minimum. |
| Hint words (last line of the same speaker) help a cut sentence *(benefit unverified)* | **NOT RUN.** The measured pieces were cut at pauses and joined cleanly; the effect needs a sentence cut at 12 s in running speech. |
| Accuracy of short pieces against long ones (b) | English only: see 2.2. 12 s and 20 s pieces equal the 28 s reference (0 edits); 6 s pieces 1 edit (0.9 %); 3 s pieces 3 edits (2.8 %). Indonesian and switching speech: **NOT RUN**. |
| One assistant turn, delay and the whole chain (c) | Measured on Claude Code only, see 3. A turn takes 2 to 12 s (median 5.7 s) on Sonnet 5.5. |
| How much of the usage window an hour of meeting takes (c) | **Not measurable here.** See 3.3. |
| Digest of 100 cards (c) | Works: a 22 KB brief of 100 cards plus 8 updates gave a correct card named in 8 of 8 answers. |
| Second provider (`agy`) (c) | **NOT RUN** (spends the user's other quota; the Claude Code numbers answer the plan's question; M11-T02 can repeat on `agy`). |

## 2. Speech evidence

### 2.1 Streaming delay (`live_spike stream`)
The clip is fed in real time in steps of 0.5 s. Each step runs the Silero voice detector on the unsent tail; a piece is sent when speech has been quiet for 0.5 s, or reaches 12 s, and is at least 2 s (the last piece of the clip is exempt). Pieces go to `Speech` with priority `Live`, language fixed to English.

Clip with pauses, 10 pieces (each is one sentence):

| Measure | Value |
|---|---|
| Piece length | 1.7 to 6.0 s |
| Model run per piece | 0.29 to 0.66 s (median 0.50) |
| Speech end to text | 1.0 to 1.57 s (median 1.27, p90 1.42) |
| Split of the delay | 0.5 s pause rule + about 0.25 s padding + step rounding (up to 0.5 s) + model run |
| Silero on the growing tail | 83 calls, median 18.7 ms, max 58 ms (second run with video: max 288 ms) |
| Text against a whole-file pass | 1 word different of 106 (0.9 %): "Kuta" for "Kuda" (the pause-cut run; the 12 s-cap run lost the word "The" at a cut, see below) |

Clip without pauses (cut by the 12 s cap): 3 pieces of 12.3, 12.3 and 7.4 s; model run 0.66 to 0.71 s; delay of the piece end 0.7 to 1.3 s. The first sentences of a piece wait for the cut: per sentence up to 10.3 s. So for running speech the "delay" is dominated by the 12 s cap, not the model. The hard cut at 12 s was **not clean**: of three cuts, the first fell after a comma ("...disk space guard," | "and Buddy..."), and the second cut (24.6 s) swallowed the word "The" of "The action item" (the text starts "action item is"). The last piece (7.4 s, no punctuation, no capitals: "...by friday if the fukin backend is too slow we will try cuda that is all for today") lost its sentence marks. So a cut inside running speech loses a word and punctuation: 1 word of 106 (plus the 1 "Kuda" word) and the text of that piece is rougher. `Chunker` should cut at the quietest 0.1 s inside the last 3 s before the cap, and the next piece should start 0.25 s before the cut (overlap) with the last line as hint; the final pass repairs the record.

Warm-up: the first piece after a fresh build took 10.3 s (shader compile; 1.5 to 2.1 s on later runs). The Realtime start dialog must show "loading the speech model" and load the model at the start of the recording, not at the first piece.

### 2.2 Accuracy by piece length (`live_spike sweep`)
Reference: the whole clip with pieces up to 28 s (2 pieces, 106 words). Word edit distance to it:

| Longest piece | Pieces | Total time | Edits (of 106 words) |
|---|---|---|---|
| 28 s (reference) | 2 | 1.40 s | 0 |
| 20 s | 3 | 1.82 s | 0 |
| 12 s | 4 | 1.84 s | 0 |
| 6 s | 9 | 3.29 s | 1 (0.9 %): "Kuda" read as "CUDA" |
| 3 s | 16 | 5.17 s | 3 (2.8 %): a dropped "by", a full stop for a comma, "card. card." repeated at a cut |
| streamed (pause cut, 12 s cap) | 10 | n/a | 1 (0.9 %) |

Words the model gets wrong in every run, whatever the length: "Vulkan" ("Fukan"), "CUDA" ("Kuda"). A hint list would address those (not tested).

### 2.3 Language on short slices (`live_spike lang`)
English clip, slices of speech cut at fixed lengths: 0.5 s 55 slices, 1 s 24, 2 s 7, 3 s 4, longer none. Detected as English: all. See table 1 for what is not tested (Indonesian).

### 2.4 Graphics memory and final pass together (`live_spike dual`)
One `WhisperContext`, two `WhisperState`s in two threads (final pass loop over the 41 s clip, and an 8 s live piece every 0.2 s):

| Step (Vulkan figures, RTX 4060) | Used |
|---|---|
| Before | 768 MiB (other programs) |
| After model | 2318 MiB (+1550) |
| After state 1 | 2737 MiB (+419) |
| After state 2 | 3155 MiB (+418) |
| During final pass | 3346 MiB |

| 8 s live piece | Alone | While the final pass runs in parallel |
|---|---|---|
| Median | 0.449 s | 0.511 s |
| p90 / max | n/a / 0.52 s | 0.638 s / 0.753 s |

The final pass of the 41 s clip took 1.4 s alone and 1.86 to 2.30 s with live pieces in parallel (10 passes). So parallel use is possible with about 15 % slowdown, at a cost of 418 MiB for a second state. The planned `Speech` worker runs one job at a time (live before final), which needs only one state, and the live piece waits at most one final piece (up to about 1 s). **Serial is enough; no second state is needed.**

With the video recorder running (`capture_spike` 1080p30): the Vulkan figure after model load stayed 2836 MiB (same as without); `nvidia-smi` before the model load showed 2806 MiB versus 2732 MiB idle, about 75 MiB for the capture program. (`nvidia-smi` reports about 2 GB more than the Vulkan list for the idle baseline, probably other programs' shared memory; only differences are used here.)

## 3. The assistant (hand-driven Claude Code)

### 3.1 Method
`claude -p` in an empty folder (so no project files), model `claude-sonnet-5-5`, session kept with `--session-id` then `--resume`, `--allowedTools Write --permission-mode acceptEdits`. Turn 1 carried a brief and a digest of 100 cards (22,135 bytes: key, status, assignee, 150 characters of result). Turns 2 to 8 each carried one update of 2 to 3 lines (about 150 characters) with "Floor changes". The assistant wrote one `outbox\turn-N.json` per turn as the brief says. (A real agent runs in a terminal; `-p` is the same model and tools without the terminal; the typing and idle wait of the real flow add a second or two **(unverified)**.)

### 3.2 Results (one run, 8 turns)

| Turn | CLI time (`duration_ms`) | Wall incl. CLI start | Model calls | New input / output tokens | Suggestion |
|---|---|---|---|---|---|
| 1 (brief + digest) | 11.8 s | 15.1 s | 5 | 41,070 cache write, 892 out | named the right card (AMN-27) |
| 2 | 5.7 s | 9.1 s | 2 | 5,914 / 486 | right: AMN-27 done; AMN-31 blocked |
| 3 | 5.6 s | 9.0 s | 2 | 5,882 / 443 | right: AMN-40 should be blocked |
| 4 | 6.5 s | 9.8 s | 2 | 6,181 / 556 | right: AMN-55 reassigned |
| 5 | 8.7 s | 12.3 s | 3 | 6,251 / 754 | right: AMN-60 still todo |
| 6 (small talk) | 2.1 s | 6.4 s | 1 | 1,545 / 61 | **wrote no file**, as asked |
| 7 | 5.0 s | 9.5 s | 2 | 5,146 / 401 | conflict AMN-12 todo vs blocked |
| 8 | 5.9 s | 9.5 s | 2 | 5,860 / 451 | conflict: AMN-90 exists already (an artefact of the made-up digest) |

- Turn time after the first: 2.1 to 8.7 s, median 5.7 s. Each turn read about 80 to 230 thousand cached input tokens in total (the digest is re-read from the cache for every model call, which is cheap but counts in the CLI's figures).
- The context after the brief is about 20 K tokens and grew about 1.5 K per turn: 70 % of a 200 K window is far off (about 100 turns), and the plan's clear at 70 % is about right.
- Whole delay in the plan's budget: text 1.3 s + wait for the assistant (up to 10 s after its last turn, plus up to 3 s pause rule) + turn 6 s = about 8 to 20 s. Target 60 s: **met with margin**. Worst case with continuous speech: add up to 10 s.
- Quality: 7 of 8 suggestions were right and tied to a card; both "conflict" suggestions match the made-up digest. The test did not feed misheard words (Whisper errors), so risk 4 is not tested.
- Reported cost (an estimate, subscription): US$0.47 for 8 turns (about $0.06 per turn).

### 3.3 Usage window (reported for the user, not a cap)
`claude -p "/usage"` from PowerShell (no model turn, 1.3 s) before and after: **Current session 64 % -> 68 %, week 66 % -> 67 %**. This account runs other agents at the same time (the office had several running), so the four points cannot be assigned to the 8 turns; they are at best an upper bound. If all four points were these 8 turns, 1 hour at the Fast pace (one update about every 30 s, 120 turns) would take about 60 % of a 5-hour window, and the Calm pace (60 s, 60 turns) about 30 %. Treat as an upper bound with a wide error; the percentages are whole numbers. The plan's check "the start dialog shows a line when the window is at 80 % or more" stays and matters. **A better figure needs a quiet account**: M11-T02 should read `/usage` before and after a one-hour run with nothing else running.

Two things found on the way that change the plan's notes:
- **Git Bash changes `/usage` into a path** (`C:/Program Files/Git/usage`) and the CLI then runs a real model turn (it cost two Opus turns here before I noticed). The app does not use a shell, so it is fine, but the usage reader and any test script must pass `/usage` without a shell that rewrites paths (PowerShell worked: 0 turns).
- Without `--model`, `claude -p` in this folder ran **Opus 5.5**, not the floor's setting; the assistant must get its model explicitly (plan 2.4: provider and model setting).

## 4. Changes to the plan (applied to `plan-m11.md`)
1. Delay rows (2.3, 2.4): measured numbers added; the 15 s text budget is far larger than needed (1.3 s with pauses); running speech is bounded by the 12 s cap, not by the model.
2. Section 2.3 "Graphics card": live and final pass in one worker, one state; a second state costs 418 MiB and is not needed. Video recording at the same time is measured and harmless (English, 1080p30).
3. Short pieces: keep 2 s minimum, but the 3 s test showed 2.8 % errors against 0.9 % at 6 s and 0 at 12 s; prefer to close a piece at a pause and let the 12 s cap carry the rest. Indonesian risk 3 stays open.
4. Cut at the cap: cut at the quietest point of the last 3 s, not at exactly 12 s.
5. Assistant: turn 5.7 s median (Sonnet 5.5); 22 KB digest is fine; set the model explicitly; the usage-window figure is not measured (needs a quiet account).
6. M11-B03 note: `Chunker` streaming needs no change in how pieces are sent to `Speech`; the program's streaming logic (grow tail, Silero each 0.5 s step at 19 to 45 ms median) is a working model for it.

## 5. Not run
Indonesian and mixed speech (no clip), hint-word benefit, `agy` as the second provider, one hour of meeting, a real microphone with crosstalk, the hardware encoder check, a cut inside a word at the 12 s cap, the model's behaviour on wrong words in the update.
