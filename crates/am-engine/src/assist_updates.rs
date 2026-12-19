//! Updates to the meeting assistant (milestone 11, task M11-B05, plan-m11.md 2.6; criteria F19.3a to
//! F19.3e and F19.3i).
//!
//! Each engine turn this module takes what the live pass said ([`Meetings::take_live_news`]), keeps
//! the speech not yet sent, and when the send rule ([`core::send_decision`], pace Fast or Calm) says
//! so, types ONE update into the assistant's queue (kind `meeting`): the new lines as `You:` and
//! `Others:` and the floor changes since the last update. An update is built at the moment the
//! assistant can take it and holds everything not yet sent, so there is never a backlog. A floor
//! change alone sends nothing. "Ask the assistant" is an item of its own, marked as a question.
//! Every update writes a `turn` line to `suggestions.jsonl` (what the Tester measures the delay
//! with). Nothing here blocks: the snapshot reads small files, as `assist_snapshot` does.
//!
//! The pause is `Run::paused` (B04). The refresh of the context is `assist_watch` (B04), driven by
//! `updates_since_brief`, which [`Floor::assist_note_update_sent`] counts.

use crate::api::{AssistEvent, EngineEvent};
use crate::floor::{now_iso, Floor};
use crate::live::{LiveOut, SKIPPED_TEXT};
use am_core::assist::{
    self as core, AssistState, DigestInput, Line, LiveLine, SendDecision, SendInput,
    SuggestionsState, TurnLine,
};
use am_core::eventlog::EventKind;
use am_core::layout::MeetingLayout;
use am_core::queue::QueueItem;
use am_core::registry::AgentState;
use serde_json::json;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The longest question text typed to the assistant.
const ASK_MAX_CHARS: usize = 1_000;
/// After a failed add to the queue, the next try comes this much later.
const RETRY_AFTER: Duration = Duration::from_secs(5);

/// One line of live text and when it reached the engine.
struct Pending {
    line: LiveLine,
    at: Instant,
}

/// What the updates remember (one per meeting run; reset with the run).
#[derive(Default)]
pub(crate) struct Updates {
    /// Speech not sent yet.
    pending: Vec<Pending>,
    /// The floor as the assistant last knew it (brief or last update).
    base: Option<DigestInput>,
    /// When a card was seen to move to done between two snapshots (ISO).
    done_at: BTreeMap<String, String>,
    last_speech: Option<Instant>,
    last_send: Option<Instant>,
    /// When the assistant's last turn ended; `None` before its first.
    last_turn_end: Option<Instant>,
    was_busy: bool,
    /// The assistant these figures belong to (a new agent is a new brief).
    agent: Option<String>,
    since_brief: u32,
    /// Seconds of recording of the newest line heard.
    last_t1: f64,
    /// Questions of the user waiting to be typed.
    asks: Vec<String>,
    /// The number of the last turn written (`None`: not read from the file yet).
    turn: Option<u32>,
    retry_at: Option<Instant>,
}

impl Updates {
    /// The turn number the next update gets (the file is read once).
    fn next_turn(&mut self, path: &std::path::Path) -> u32 {
        let n = match self.turn {
            Some(n) => n + 1,
            None => SuggestionsState::load(path).next_turn(),
        };
        self.turn = Some(n);
        n
    }

    /// The number of the turn of the update sent last (`0` before the first); a suggestion that
    /// arrives answers this turn.
    #[allow(dead_code)] // read by M11-B06
    pub(crate) fn last_turn(&self) -> u32 {
        self.turn.unwrap_or(0)
    }

    fn words(&self) -> u32 {
        self.pending
            .iter()
            .map(|p| p.line.text.split_whitespace().count() as u32)
            .sum()
    }
}

/// `AssistEvent` for a news item of the live pass that is not a line; `None` for the rest.
pub(crate) fn behind_event(n: &LiveOut) -> Option<AssistEvent> {
    match n {
        LiveOut::Behind { seconds } => Some(AssistEvent::Behind { seconds: *seconds }),
        _ => None,
    }
}

impl Floor {
    /// One engine turn of the updates (called from `assist_tick` after the assistant was watched).
    pub(crate) fn assist_updates_tick(&mut self) {
        let news = self.meetings.take_live_news();
        let recording = self.meetings.realtime_recording().is_some();
        let Some(run) = self.assist.run.as_ref() else {
            self.assist.upd = Updates::default();
            return;
        };
        let agent = run.agent.clone();
        let since = run.updates_since_brief;
        let (title, started_at) = (run.title.clone(), run.started_at.clone());

        // A new assistant or a refreshed one got a new brief: its digest and the last minutes of live
        // text are in it, so the speech waiting and the "what changed" start again from now.
        if agent != self.assist.upd.agent || since < self.assist.upd.since_brief {
            self.assist.upd.pending.clear();
            self.assist.upd.base = None;
            self.assist.upd.agent = agent.clone();
            self.assist.upd.since_brief = since;
            if agent.is_some() {
                let snap = self.snapshot_stamped(&title, &started_at);
                self.assist.upd.base = Some(snap);
            }
        }

        let now = Instant::now();
        let mut behind = vec![];
        for n in news {
            if let Some(e) = behind_event(&n) {
                behind.push(e);
                continue;
            }
            let LiveOut::Segment(s) = n else { continue };
            let text = s.text.trim();
            if text.is_empty() || text == SKIPPED_TEXT {
                continue;
            }
            let u = &mut self.assist.upd;
            u.last_speech = Some(now);
            u.last_t1 = u.last_t1.max(s.t1);
            if agent.is_some() {
                u.pending.push(Pending {
                    line: LiveLine {
                        t0: s.t0,
                        t1: s.t1,
                        speaker: s.speaker,
                        text: text.to_owned(),
                    },
                    at: now,
                });
            }
        }
        for e in behind {
            if let (AssistEvent::Behind { seconds }, Some(run)) = (&e, self.assist.run.as_mut()) {
                run.view.behind_seconds = *seconds;
            }
            self.emit(EngineEvent::Assist(e));
            self.assist_publish();
        }

        let Some(agent) = agent else {
            self.assist.upd.asks.clear();
            return;
        };
        if !recording {
            // the recording ended: no further update
            self.assist.upd.pending.clear();
            self.assist.upd.asks.clear();
            return;
        }
        self.assist_updates_send(&agent, &title, &started_at);
    }

    /// The assistant's idle/busy bookkeeping and the two ways something is typed to it.
    fn assist_updates_send(&mut self, agent: &str, title: &str, started_at: &str) {
        let Some(rt) = self.rts.get(agent) else {
            return;
        };
        let busy = !(rt.state == AgentState::Idle && rt.in_flight.is_none());
        let queue_empty = rt.queue.open_count() == 0;
        let alive = rt.alive();
        let now = Instant::now();
        {
            let u = &mut self.assist.upd;
            if u.was_busy && !busy {
                u.last_turn_end = Some(now);
            }
            u.was_busy = busy;
        }
        let Some(run) = self.assist.run.as_ref() else {
            return;
        };
        let view_state = run.view.state;
        let paused = run.paused;
        let pace = run.settings.pace;
        // The assistant can take something typed now: it finished its brief, is not stalled and
        // nothing waits in its queue.
        let ready = alive
            && !busy
            && queue_empty
            && matches!(view_state, AssistState::Listening | AssistState::Paused);
        if !ready {
            return;
        }
        if self.assist.upd.retry_at.is_some_and(|t| now < t) {
            return;
        }

        // the user's question goes first, as an item of its own
        if !self.assist.upd.asks.is_empty() {
            let q = self.assist.upd.asks.remove(0);
            self.assist_send_ask(agent, &q);
            return;
        }

        let u = &self.assist.upd;
        let decision = core::send_decision(
            pace,
            &SendInput {
                idle: true,
                paused,
                new_words: u.words(),
                secs_since_turn_end: u.last_turn_end.map(|t| now.duration_since(t).as_secs_f64()),
                secs_since_last_send: u.last_send.map(|t| now.duration_since(t).as_secs_f64()),
                silence_secs: u
                    .last_speech
                    .map_or(0.0, |t| now.duration_since(t).as_secs_f64()),
                oldest_word_secs: u
                    .pending
                    .first()
                    .map_or(0.0, |p| now.duration_since(p.at).as_secs_f64()),
            },
        );
        if decision != SendDecision::Send {
            return;
        }

        // The update is made now and holds everything not sent yet.
        let snap = self.snapshot_stamped(title, started_at);
        let u = &self.assist.upd;
        let changes = u
            .base
            .as_ref()
            .map(|b| core::floor_changes(b, &snap))
            .unwrap_or_default();
        let lines: Vec<LiveLine> = u.pending.iter().map(|p| p.line.clone()).collect();
        let up = core::build_update(&lines, &changes);
        if up.text.is_empty() {
            self.assist.upd.pending.clear();
            return;
        }
        let text = core::cut_chars(&up.text, core::UPDATE_MAX_CHARS).0;
        let Some(item_id) = self.assist_type(agent, QueueItem::meeting(text)) else {
            return;
        };
        let u = &mut self.assist.upd;
        u.pending.clear();
        u.base = Some(snap);
        u.last_send = Some(now);
        self.assist_note_update_sent(item_id);
        let since = self
            .assist
            .run
            .as_ref()
            .map_or(0, |r| r.updates_since_brief);
        self.assist.upd.since_brief = since;
        self.assist_write_turn(TurnLine {
            t0: up.t0,
            t1: up.t1,
            words: up.words,
            changes: up.changes as u32,
            dropped: up.lines_left_out as u32,
            ..Default::default()
        });
    }

    /// Put one item into the assistant's queue; `None` when the queue refused it (tried again
    /// later).
    fn assist_type(&mut self, agent: &str, item: QueueItem) -> Option<String> {
        let rt = self.rts.get_mut(agent)?;
        match rt.queue.add(item) {
            Ok(id) => {
                self.qdirty.insert(agent.to_owned());
                self.log(
                    EventKind::QueueAdd,
                    Some(agent),
                    json!({ "item": id, "source": "app", "kind": "meeting" }),
                );
                Some(id)
            }
            Err(e) => {
                self.assist.upd.retry_at = Some(Instant::now() + RETRY_AFTER);
                self.note_err::<(), _>(
                    "floor.file_write",
                    Some(agent),
                    "queue a meeting update",
                    Err(e),
                );
                None
            }
        }
    }

    /// One line `turn` of `suggestions.jsonl`.
    fn assist_write_turn(&mut self, mut t: TurnLine) {
        let Some(run) = self.assist.run.as_ref() else {
            return;
        };
        let path = MeetingLayout::at(&run.dir).suggestions_jsonl();
        t.turn = self.assist.upd.next_turn(&path);
        t.sent_at = now_iso();
        let res = core::append(&path, &Line::Turn(t));
        self.note_err("floor.file_write", None, "write suggestions.jsonl", res);
    }

    /// A question of the user, typed as an update of its own (plan 2.6 "The user asks").
    fn assist_send_ask(&mut self, agent: &str, question: &str) {
        let text = format!(
            "Question from the user (answer it with one suggestion of kind \"answer\"):\n{question}"
        );
        let Some(item_id) = self.assist_type(agent, QueueItem::meeting(text)) else {
            self.assist.upd.asks.insert(0, question.to_owned());
            return;
        };
        self.assist_note_update_sent(item_id);
        let since = self
            .assist
            .run
            .as_ref()
            .map_or(0, |r| r.updates_since_brief);
        let u = &mut self.assist.upd;
        u.since_brief = since;
        u.last_send = Some(Instant::now());
        let t = u.last_t1;
        self.assist_write_turn(TurnLine {
            t0: t,
            t1: t,
            words: question.split_whitespace().count() as u32,
            ..Default::default()
        });
    }

    /// `AssistAsk`: the "Ask the assistant" box. Refused when no assistant listens.
    pub(crate) fn assist_ask(&mut self, meeting: &str, text: &str) {
        let refuse = |s: &Self, why: &str| {
            s.emit(EngineEvent::Assist(AssistEvent::Refused {
                reason: why.to_owned(),
            }))
        };
        let Some(run) = self.assist.run.as_ref() else {
            return refuse(self, "no meeting is recording in Realtime");
        };
        if run.meeting != meeting {
            return refuse(self, "this meeting is not recording");
        }
        if run.view.live_only || run.agent.is_none() {
            return refuse(self, "this meeting has no assistant to ask");
        }
        if self.meetings.realtime_recording().is_none() {
            return refuse(self, "the meeting has ended");
        }
        let (q, _) = core::cut_chars(
            text.split_whitespace().collect::<Vec<_>>().join(" ").trim(),
            ASK_MAX_CHARS,
        );
        if q.is_empty() {
            return refuse(self, "the question is empty");
        }
        self.assist.upd.asks.push(q);
    }

    /// The floor now, with the time a card moved to done when the board does not say: a card that
    /// was not done in the last snapshot and is now gets the time of this one.
    fn snapshot_stamped(&mut self, title: &str, started_at: &str) -> DigestInput {
        let mut snap = self.assist_snapshot(title, started_at);
        let now = now_iso();
        let u = &mut self.assist.upd;
        for c in snap.cards.iter_mut().filter(|c| c.status == "done") {
            if c.done_at.is_some() {
                continue;
            }
            if let Some(t) = u.done_at.get(&c.key) {
                c.done_at = Some(t.clone());
                continue;
            }
            let was_done = u
                .base
                .as_ref()
                .is_some_and(|b| b.cards.iter().any(|o| o.key == c.key && o.status == "done"));
            if u.base.is_some() && !was_done {
                u.done_at.insert(c.key.clone(), now.clone());
                c.done_at = Some(now.clone());
            }
        }
        snap
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn behind_news_becomes_the_behind_event() {
        assert_eq!(
            behind_event(&LiveOut::Behind { seconds: 25 }),
            Some(AssistEvent::Behind { seconds: 25 })
        );
        assert_eq!(behind_event(&LiveOut::Ended), None);
    }

    #[test]
    fn turn_numbers_count_on_from_the_file() {
        let dir = std::env::temp_dir().join(format!("am-upd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("suggestions.jsonl");
        let _ = std::fs::remove_file(&p);
        let mut u = Updates::default();
        assert_eq!(u.next_turn(&p), 1);
        core::append(
            &p,
            &Line::Turn(TurnLine {
                turn: 1,
                ..Default::default()
            }),
        )
        .unwrap();
        assert_eq!(u.next_turn(&p), 2);
        let mut v = Updates::default();
        assert_eq!(v.next_turn(&p), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
