//! Taking in the suggestions of the meeting assistant (milestone 11, task M11-B06, plan-m11.md
//! 2.7, 2.8, 2.14; criteria F19.3f to F19.3h, F19.5b, F19.5c, F19.8d).
//!
//! The assistant answers through the file protocol: one outbox file with `"to": "meeting"`. The
//! router gives the file to [`Floor::assist_intake_route`] before it parses it as a message (the
//! file has no `subject`). Here it is read as an `am_core::assist::Reply`, checked and de-doubled,
//! appended to `suggestions.jsonl`, and shown through `AssistEvent`s. Everything else the assistant
//! writes (a message to anyone, a spawn request, an agent request) is refused: it is suggest-only.
//! The user's Pin, Dismiss and "Clear all" come in as `mark` lines of the same file.
//!
//! One engine thread: a small file is read and appended per answer, nothing waits.

use crate::api::{AssistEvent, EngineEvent};
use crate::floor::{now_iso, Floor};
use am_core::assist::{
    self as core, logdata, Known, Line, MarkLine, MarkState, SuggestionLine, SuggestionsState,
    TopicLine,
};
use am_core::board::Board;
use am_core::eventlog::EventKind;
use am_core::layout::MeetingLayout;
use am_core::message::{self, MessageDraft};
use am_core::queue::Delivery;
use am_core::Act;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The sentence for every refusal of the assistant's mail (F19.3f).
pub(crate) const REFUSAL: &str = "the meeting assistant may only write to the meeting";

/// The most the meeting assistant's answer file may hold (S2). A real answer is a few hundred
/// bytes (5 suggestions of 240 characters); the connections' requests use 16 KB.
pub(crate) const MAX_ANSWER_BYTES: u64 = 64 * 1024;

/// An outbox file that cannot be read yet may still be being written.
const WRITING_GRACE: Duration = Duration::from_millis(1500);

fn file_age(p: &Path) -> Duration {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .unwrap_or(Duration::from_secs(3600))
}

/// The `to` of an outbox file's JSON, when it has one.
fn address_of(text: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    v.get("to")?.as_str().map(str::to_owned)
}

impl Floor {
    /// The assistant's outbox file is over [`MAX_ANSWER_BYTES`]: it is failed without being read
    /// (a runaway assistant must not make the engine thread read and parse a huge file).
    pub(crate) fn assist_outbox_too_large(&mut self, sender: &str, path: &Path) -> bool {
        if !self.is_assist_agent(sender) {
            return false;
        }
        let big = std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_ANSWER_BYTES);
        if big {
            self.fail_outbox(sender, path, "the answer is too large");
        }
        big
    }

    fn is_assist_agent(&self, id: &str) -> bool {
        self.registry.get(id).is_some_and(|a| a.is_assist())
    }

    /// The router asks first: is this outbox file the assistant's (or aimed at `meeting`)? `true`
    /// when it was handled here (taken in, refused or left to be read again), `false` for every
    /// ordinary message.
    pub(crate) fn assist_intake_route(&mut self, sender: &str, path: &Path, text: &str) -> bool {
        let from_assist = self.is_assist_agent(sender);
        let to = address_of(text);
        let to_meeting = to.as_deref().is_some_and(core::is_meeting_address);
        if !from_assist && !to_meeting {
            return false;
        }
        if !from_assist {
            self.fail_outbox(
                sender,
                path,
                "only the meeting assistant may write to `meeting`",
            );
            return true;
        }
        if !to_meeting {
            if to.is_none() && file_age(path) < WRITING_GRACE {
                return true; // maybe still being written
            }
            self.fail_outbox(sender, path, REFUSAL);
            return true;
        }
        let reply = match core::Reply::from_text(text) {
            Ok(r) => r,
            Err(e) => {
                if file_age(path) >= WRITING_GRACE {
                    self.fail_outbox(sender, path, &e);
                }
                return true;
            }
        };
        let Some((meeting, dir)) = self
            .assist
            .run
            .as_ref()
            .map(|r| (r.meeting.clone(), r.dir.clone()))
        else {
            self.fail_outbox(sender, path, "no Realtime meeting is running");
            return true;
        };
        if reply.work.as_deref().is_some_and(|w| w != meeting) {
            self.fail_outbox(sender, path, "`work` is not the meeting that is running");
            return true;
        }
        self.assist_take_in(sender, path, reply, &meeting, &dir);
        true
    }

    /// Check the answer, drop the doubles, append the lines, show them.
    fn assist_take_in(
        &mut self,
        sender: &str,
        path: &Path,
        reply: core::Reply,
        meeting: &str,
        dir: &Path,
    ) {
        let file = MeetingLayout::at(dir).suggestions_jsonl();
        let mut state = SuggestionsState::load(&file);
        let board = Board::load(&self.layout).unwrap_or_default();
        let agents: Vec<String> = self
            .registry
            .agents
            .iter()
            .filter(|a| !a.archived && !a.is_assist())
            .map(|a| a.id.clone())
            .collect();
        let known = Known::new(board.cards.iter().map(|c| c.id.clone()), agents);
        let checked = core::check(reply, &known);
        let t = self.assist_clock();
        let (turn, t0, t1) = state
            .turns
            .last()
            .map_or((state.next_turn(), 0.0, t), |x| (x.turn, x.t0, x.t1));
        let now = now_iso();

        if let Some(text) = checked.topic {
            if state.topic.as_ref().map(|x| x.text.as_str()) != Some(text.as_str()) {
                let line = Line::Topic(TopicLine {
                    time: now.clone(),
                    t,
                    turn,
                    text: text.clone(),
                });
                if self.assist_append(&file, &line) {
                    state.apply(&line);
                    self.emit(EngineEvent::Assist(AssistEvent::Topic { text, t }));
                }
            }
        }
        let mut seen: Vec<SuggestionLine> = state.entries.iter().map(|e| e.line.clone()).collect();
        for s in checked.suggestions {
            if core::is_double(s.kind, &s.text, &s.cards, t, &seen) {
                continue;
            }
            let line = SuggestionLine {
                seq: state.next_seq(),
                time: now.clone(),
                t,
                turn,
                kind: s.kind,
                text: s.text,
                cards: s.cards,
                agents: s.agents,
                quote: s.quote,
                t0,
                t1,
            };
            let l = Line::Suggestion(line.clone());
            if !self.assist_append(&file, &l) {
                continue;
            }
            state.apply(&l);
            seen.push(line.clone());
            self.log(
                EventKind::AssistSuggestion,
                Some(sender),
                logdata::suggestion(meeting, line.seq, line.kind, &line.cards),
            );
            self.emit(EngineEvent::Assist(AssistEvent::Suggestion(
                core::SuggestionView::from_line(&line, MarkState::New),
            )));
        }
        // The file is taken in: it goes to `.sent`, an answer is no longer awaited.
        let draft = MessageDraft {
            to: core::MEETING_ADDRESS.to_owned(),
            act: Act::Inform,
            subject: "meeting suggestions".into(),
            body: String::new(),
            work: Some(meeting.to_owned()),
            in_reply_to: None,
            attachments: vec![],
            delivery: Delivery::Idle,
        };
        let stamped = message::stamp(&draft, sender, core::MEETING_ADDRESS, 1);
        let res = message::mark_sent(&self.layout, sender, path, &stamped);
        self.note_err("router.file", Some(sender), "file a meeting answer", res);
        self.assist_note_answer();
        self.assist_after_change(&state);
    }

    fn assist_append(&self, file: &Path, line: &Line) -> bool {
        let res = core::append(file, line);
        self.note_err(
            "router.file",
            None,
            "append to suggestions.jsonl",
            res.map_err(|e| e.to_string()),
        )
    }

    /// The count of new suggestions, the `live` block and the state line follow the file.
    fn assist_after_change(&mut self, state: &SuggestionsState) {
        let new = state
            .entries
            .iter()
            .filter(|e| e.state == MarkState::New)
            .count() as u32;
        let total = state.entries.len() as u32;
        if let Some(run) = self.assist.run.as_mut() {
            run.view.new_count = new;
        }
        self.assist_publish();
        self.assist_sync_live_block(Some(total));
    }

    /// Write the assistant's part of the `live` block of `meeting.json` (same block as the live
    /// pass writes: `get_or_insert_with`). `suggestions` is the count when it is known.
    pub(crate) fn assist_sync_live_block(&mut self, suggestions: Option<u32>) {
        let Some(run) = self.assist.run.as_ref() else {
            return;
        };
        let id = run.meeting.clone();
        let agent = run.agent.clone();
        let provider = run.provider.clone();
        let model = run.model.clone();
        let pace = run.settings.pace;
        let hidden = run.view.hidden_from_capture;
        let live_only = run.view.live_only;
        self.meetings.update_live(&id, |l| {
            if let Some(a) = agent {
                l.assistant = Some(a);
            }
            if !live_only && !provider.is_empty() {
                l.provider = Some(provider);
                l.model = Some(model).filter(|m| !m.is_empty());
            }
            l.pace = pace;
            l.hidden_from_capture = hidden;
            if let Some(n) = suggestions {
                l.suggestions = n;
            }
        });
    }

    // ---- the user's marks ------------------------------------------------------------------------

    /// The file of a meeting that runs or is past; `None` when the id is not a meeting folder.
    fn assist_file_of(&self, meeting: &str) -> Option<PathBuf> {
        if let Some(r) = self.assist.run.as_ref().filter(|r| r.meeting == meeting) {
            return Some(MeetingLayout::at(&r.dir).suggestions_jsonl());
        }
        if !crate::meeting_files::valid_id(meeting) {
            return None;
        }
        let dir = self.layout.meeting_dir(meeting);
        dir.is_dir()
            .then(|| MeetingLayout::at(&dir).suggestions_jsonl())
    }

    fn assist_refused(&self, reason: &str) {
        self.emit(EngineEvent::Assist(AssistEvent::Refused {
            reason: reason.to_owned(),
        }));
    }

    /// `AssistMark`: Pin, dismiss or restore one suggestion of the running or a past meeting.
    pub(crate) fn assist_mark(&mut self, meeting: &str, seq: u32, state: MarkState) {
        let Some(file) = self.assist_file_of(meeting) else {
            return self.assist_refused("not a meeting");
        };
        let mut st = SuggestionsState::load(&file);
        let Some(cur) = st
            .entries
            .iter()
            .find(|e| e.line.seq == seq)
            .map(|e| e.state)
        else {
            return self.assist_refused("no such suggestion");
        };
        if cur != state {
            let line = Line::Mark(MarkLine {
                seq,
                state,
                time: now_iso(),
            });
            if !self.assist_append(&file, &line) {
                return;
            }
            st.apply(&line);
        }
        self.emit(EngineEvent::Assist(AssistEvent::Marked { seq, state }));
        if self
            .assist
            .run
            .as_ref()
            .is_some_and(|r| r.meeting == meeting)
        {
            self.assist_after_change(&st);
        }
    }

    /// `AssistClear`: "Clear all" dismisses what is shown and not kept. A pinned suggestion stays:
    /// it was kept for the summary on purpose.
    pub(crate) fn assist_clear(&mut self, meeting: &str) {
        let Some(file) = self.assist_file_of(meeting) else {
            return self.assist_refused("not a meeting");
        };
        let st = SuggestionsState::load(&file);
        let shown: Vec<u32> = st
            .entries
            .iter()
            .filter(|e| e.state == MarkState::New)
            .map(|e| e.line.seq)
            .collect();
        for seq in shown {
            self.assist_mark(meeting, seq, MarkState::Dismissed);
        }
    }

    // ---- the refusals of requests ----------------------------------------------------------------

    /// Agent requests the assistant dropped into its own folder are refused (the app reads only the
    /// orchestrator's; this moves the file away with the reason and logs it).
    pub(crate) fn assist_refuse_agent_requests(&mut self) {
        let ids: Vec<String> = self
            .registry
            .agents
            .iter()
            .filter(|a| a.is_assist())
            .map(|a| a.id.clone())
            .collect();
        for id in ids {
            let l = self.layout.agent(&id);
            for path in message::json_files(&l.agent_requests()) {
                if file_age(&path) < WRITING_GRACE {
                    continue;
                }
                let name = path.file_name().map(|n| n.to_owned()).unwrap_or_default();
                let failed = l.agent_requests_failed();
                let res = message::move_file(&path, &failed.join(&name));
                self.note_err(
                    "floor.file_write",
                    Some(&id),
                    "move a refused agent request",
                    res,
                );
                let mut r = name.to_string_lossy().into_owned();
                r.push_str(".note.txt");
                let res = am_core::fsutil::atomic_write(&failed.join(r), REFUSAL.as_bytes());
                self.note_err(
                    "floor.file_write",
                    Some(&id),
                    "write the note of a refused agent request",
                    res,
                );
                self.log(
                    EventKind::Message,
                    Some(&id),
                    serde_json::json!({ "failed": true, "reason": REFUSAL, "request": "agent" }),
                );
            }
        }
    }

    /// A spawn request whose folder is the assistant's is refused (see `scan_spawn_requests`).
    pub(crate) fn assist_owns_requests(&self, parent: &str) -> bool {
        self.is_assist_agent(parent)
    }
}
