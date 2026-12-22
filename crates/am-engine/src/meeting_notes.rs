//! Meeting notes (milestone 10, plan-m10.md 2.7 and 2.8; task M10-B08; criteria F18.6d, F18.7a to
//! F18.7f, F18.8a).
//!
//! After the final pass (`Meetings::finish_pass`) a temp named "Meeting notes" is started through the
//! spawner, on the floor of the meeting, in the project folder, outside the temps switch and its cap.
//! The meeting stays in `writing-notes` until the temp reports `done` (the router tears it down and
//! calls [`Floor::notes_temp_ended`] from `remove_temp`) or 20 minutes pass. `notes.md` must then have
//! every section; otherwise the meeting is `failed` at the notes step and "Write notes again"
//! (`MeetingNotes`) starts a new temp. The proposals of `## Proposed cards` go into `meeting.json`;
//! a card is made only by `MeetingCreateCard`, once per proposal, through the board's normal path.
//!
//! The state of a running step lives in [`NotesRun`] (inside `Meetings`); everything that needs the
//! floor (spawner, board, chat) is the `impl Floor` at the end.

use crate::api::*;
use crate::floor::Floor;
use crate::meeting::{Env, Meetings};
use crate::meeting_files as files;
use am_core::board::{with_board, NewCard, Status};
use am_core::chat::{Post, Tag, USER};
use am_core::eventlog::EventKind;
use am_core::layout::{MeetingLayout, LEAD_ID};
use am_core::meeting::{
    self, FailedStep, MeetingFile, MeetingState, NotesState, Proposal, ProposedRead,
};
use am_core::spawn::SpawnRequest;
use serde_json::json;
use std::path::Path;
use std::time::{Duration, Instant};

/// A notes temp that has not reported `done` after this long is torn down and the step fails (F18.7d).
pub(crate) const NOTES_LIMIT: Duration = Duration::from_secs(20 * 60);
/// The name of the temp.
pub(crate) const TEMP_NAME: &str = "Meeting notes";

/// One meeting whose notes are being written.
pub(crate) struct NotesRun {
    pub id: String,
    pub title: String,
    pub mode: MeetingMode,
    pub seconds: u64,
    /// Agent id of the temp once it is started.
    pub temp: Option<String>,
    pub started: Option<Instant>,
    /// Why the temp has not started: the floor is paused.
    pub wait: Option<String>,
    /// `tasks.json` as it was when the temp started (`Some(None)`: the file was not there). The
    /// notes temp must not change the board, so the file is put back when it ends (M10-R3).
    pub tasks_snap: Option<Option<Vec<u8>>>,
}

/// The bytes of `tasks.json` now, or `None` when the file is not there.
fn tasks_snapshot(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

/// Puts `tasks.json` back as it was in `snap` when it differs. Returns `true` when it did.
fn tasks_restore(path: &Path, snap: &Option<Vec<u8>>) -> bool {
    let now = std::fs::read(path).ok();
    if now == *snap {
        return false;
    }
    match snap {
        Some(bytes) => am_core::fsutil::atomic_write(path, bytes).is_ok(),
        None => std::fs::remove_file(path).is_ok(),
    }
}

/// Part files of a long transcript, in order.
fn part_files(layout: &MeetingLayout) -> Vec<std::path::PathBuf> {
    (1u32..)
        .map(|n| layout.transcript_part(n))
        .take_while(|p| p.is_file())
        .collect()
}

/// What the notes temp is told (plan-m10.md 2.7 "What it is told").
pub(crate) fn brief(dir: &Path, file: &MeetingFile, tasks: &Path, board: &Path) -> String {
    let l = MeetingLayout::at(dir);
    let parts = part_files(&l);
    let mut s = format!(
        "Write the notes of the meeting \"{title}\" ({date}, {mins} min).\n\n\
         Meeting folder: {dir}\n",
        title = file.title,
        date = file.started_at.get(..10).unwrap_or(&file.started_at),
        mins = file.seconds.div_ceil(60),
        dir = dir.display(),
    );
    if parts.is_empty() {
        s.push_str(&format!(
            "Read the transcript: {}\n",
            l.transcript_md().display()
        ));
    } else {
        s.push_str(&format!(
            "The transcript is long. Read these parts in order, all of them:\n{}\n",
            parts
                .iter()
                .map(|p| format!("- {}", p.display()))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    if l.suggestions_jsonl().is_file() {
        s.push_str(&format!(
            "Live suggestions made during the meeting (read them too): {}\n",
            l.suggestions_jsonl().display()
        ));
    }
    let pinned = am_core::assist::SuggestionsState::load(&l.suggestions_jsonl()).pinned();
    if !pinned.is_empty() {
        s.push_str(
            "Kept from the live suggestions (the user pinned these: name them in the notes where they belong; the app also lists them apart under \"Kept from the live suggestions\"):\n",
        );
        for p in &pinned {
            s.push_str(&format!("- [{}] {}\n", am_core::assist::clock(p.t), p.text));
        }
    }
    s.push_str(&format!(
        "The board is in {} and {} (read only: use them to name cards that were talked about).\n\n",
        tasks.display(),
        board.display()
    ));
    s.push_str(&format!(
        "Write {} with exactly these sections, in this order:\n\
         # <title>   (with the date, the length and who spoke: \"you\" is the user, \"others\" are the rest)\n\
         ## Summary   (5 to 10 lines)\n\
         ## Decisions\n\
         ## Action items   (each with the owner and, if said, a date)\n\
         ## Proposed cards   (see below)\n\
         ## Links to cards and work   (card keys that were talked about, one line each)\n\
         ## Open questions\n\
         A section with nothing to say holds the word \"None\".\n\n\
         Inside `## Proposed cards` put ONE fenced block marked `proposed-cards` holding a JSON list:\n\
         ```proposed-cards\n\
         [ {{ \"title\": \"...\", \"detail\": \"...\", \"assignee\": \"<agent id or empty>\", \"priority\": \"low | medium | high\", \"at\": \"00:12:40\" }} ]\n\
         ```\n\
         Use `[]` when no card is worth making. The app lists each proposal for the user, who decides.\n\n\
         Rules:\n\
         - Do not change tasks.json or board.md. Do not create cards yourself.\n\
         - Do not message other agents.\n\
         - Do not write outside the meeting folder.\n\
         - The transcript may have mistakes (names, numbers); say \"unclear\" rather than guess.\n\n\
         When notes.md is written, report ONE message with \"act\":\"done\" to \"user\" with a short summary (two or three lines). \
         That releases you. You have 20 minutes.",
        l.notes_md().display()
    ));
    s
}

/// The check when the temp is done: `notes.md` exists and has every section (F18.6d, F18.7d).
pub(crate) fn check_notes(dir: &Path) -> Result<ProposedRead, String> {
    let l = MeetingLayout::at(dir);
    let text =
        std::fs::read_to_string(l.notes_md()).map_err(|_| "notes.md was not written".to_owned())?;
    let missing = meeting::missing_sections(&text);
    if !missing.is_empty() {
        return Err(format!("notes.md lacks: {}", missing.join(", ")));
    }
    Ok(meeting::read_proposed_cards(&text))
}

fn proposals_of(read: &ProposedRead, old: &[Proposal]) -> Vec<Proposal> {
    read.cards
        .iter()
        .enumerate()
        .map(|(i, c)| Proposal {
            index: i,
            title: c.title.clone(),
            card: old.get(i).and_then(|o| o.card.clone()),
        })
        .collect()
}

/// Priority number on the board: 1 is the most urgent.
fn priority_number(p: &str) -> i64 {
    match p.trim().to_lowercase().as_str() {
        "high" => 1,
        "low" => 3,
        _ => 2,
    }
}

impl Meetings {
    /// The transcript is written: the notes step starts (the floor starts the temp at its next turn).
    pub(crate) fn begin_notes(&mut self, dir: &Path, file: &mut MeetingFile) {
        file.state = MeetingState::WritingNotes;
        file.failed_step = None;
        file.error = None;
        file.notes.state = NotesState::Running;
        file.notes.temp = None;
        file.notes.seconds = 0;
        self.save(dir, file);
        self.notes.retain(|n| n.id != file.id);
        self.notes.push(NotesRun {
            id: file.id.clone(),
            title: file.title.clone(),
            mode: file.mode,
            seconds: file.seconds,
            temp: None,
            started: None,
            wait: None,
            tasks_snap: None,
        });
    }

    /// Found at floor open: the app was closed while the notes were written; the temp is gone.
    pub(crate) fn notes_cut_off(&mut self, dir: &Path, mut file: MeetingFile) {
        file.state = MeetingState::Failed;
        file.failed_step = Some(FailedStep::Notes);
        file.notes.state = NotesState::Failed;
        file.error = Some("the app was closed while the notes were written".into());
        self.save(dir, &file);
        self.log(
            EventKind::MeetingFailed,
            json!({ "meeting": file.id, "step": "notes", "error": "interrupted" }),
        );
    }

    /// The notes step failed: the transcript stays, "Write notes again" is offered.
    pub(crate) fn notes_fail(&mut self, env: &Env, id: &str, reason: String) {
        let elapsed = self
            .notes
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.started.map(|t| t.elapsed().as_secs()))
            .unwrap_or(0);
        self.notes.retain(|n| n.id != id);
        let dir = env.layout.meeting_dir(id);
        let Ok(mut file) = MeetingFile::read(&dir) else {
            return self.refuse(reason);
        };
        file.state = MeetingState::Failed;
        file.failed_step = Some(FailedStep::Notes);
        file.notes.state = NotesState::Failed;
        file.notes.seconds = elapsed;
        file.error = Some(reason.clone());
        self.save(&dir, &file);
        self.log(
            EventKind::MeetingFailed,
            json!({ "meeting": id, "step": "notes", "error": reason }),
        );
        self.state_event(&file, false);
    }

    /// `notes.md` passed the check: the proposals are saved and the meeting is done again.
    pub(crate) fn notes_ok(&mut self, env: &Env, id: &str, read: &ProposedRead) -> Option<String> {
        let elapsed = self
            .notes
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.started.map(|t| t.elapsed().as_secs()))
            .unwrap_or(0);
        self.notes.retain(|n| n.id != id);
        let dir = env.layout.meeting_dir(id);
        let mut file = MeetingFile::read(&dir).ok()?;
        file.state = MeetingState::Done;
        file.failed_step = None;
        file.error = None;
        file.notes.state = NotesState::Done;
        file.notes.seconds = elapsed;
        file.proposals = proposals_of(read, &[]);
        self.save(&dir, &file);
        self.log(
            EventKind::MeetingNotes,
            json!({
                "meeting": id, "temp": file.notes.temp, "proposals": file.proposals.len(),
                "seconds": elapsed, "hint": read.hint,
            }),
        );
        self.state_event(&file, false);
        Some(file.title)
    }
}

impl Floor {
    /// The message on the floor's paused state that stops the notes temp from starting.
    fn notes_pause_reason(&self) -> Option<String> {
        self.strongest_lead_guard_pause().map(|(kind, detail)| {
            match detail.filter(|d| !d.trim().is_empty()) {
                Some(d) => format!("the floor is paused ({}): {d}", kind.name()),
                None => format!("the floor is paused ({})", kind.name()),
            }
        })
    }

    /// `MeetingNotes`: "Write notes" for a meeting without notes, "Write notes again" after a failure.
    pub(crate) fn notes_command(&mut self, id: String) {
        let env = self.meeting_env();
        let refuse = |me: &mut Floor, why: &str| {
            me.emit(EngineEvent::Meeting(MeetingEvent::Refused {
                reason: why.to_owned(),
            }))
        };
        if !files::valid_id(&id) || self.meetings.busy_with(&id) {
            return refuse(self, "this meeting is recording or being worked on");
        }
        let dir = env.layout.meeting_dir(&id);
        let Ok(mut file) = MeetingFile::read(&dir) else {
            return refuse(self, "cannot read this meeting");
        };
        let ok_state = file.state == MeetingState::Done
            || (file.state == MeetingState::Failed && file.failed_step == Some(FailedStep::Notes));
        let l = MeetingLayout::at(&dir);
        if !ok_state || !l.transcript_md().is_file() {
            return refuse(self, "this meeting has no transcript to write notes from");
        }
        // The earlier notes stay beside the new ones; the check must not pass on old text.
        if l.notes_md().is_file() {
            let prev = dir.join("notes-previous.md");
            let _ = std::fs::remove_file(&prev);
            if let Err(e) = std::fs::rename(l.notes_md(), &prev) {
                return refuse(self, &format!("cannot set the earlier notes aside: {e}"));
            }
        }
        file.proposals.clear();
        file.notes.wanted = true;
        self.meetings.begin_notes(&dir, &mut file);
        self.meetings.state_event(&file, false);
        self.meeting_flush();
    }

    /// One engine turn: start waiting notes temps, end the late ones.
    pub(crate) fn notes_tick(&mut self) {
        if self.meetings.notes.is_empty() {
            return;
        }
        let waiting: Vec<String> = self
            .meetings
            .notes
            .iter()
            .filter(|n| n.temp.is_none())
            .map(|n| n.id.clone())
            .collect();
        for id in waiting {
            self.notes_try_start(&id);
        }
        let limit = self
            .cfg
            .media
            .as_ref()
            .map_or(NOTES_LIMIT, |m| m.lock().config().notes_limit);
        let late: Vec<String> = self
            .meetings
            .notes
            .iter()
            .filter(|n| n.started.is_some_and(|t| t.elapsed() >= limit))
            .filter_map(|n| n.temp.clone())
            .filter(|t| !self.teardowns.is_tearing_down(t))
            .collect();
        for temp in late {
            self.teardown_start(&temp, "timeout", crate::teardown::TeardownOnDone::None);
        }
    }

    fn notes_try_start(&mut self, id: &str) {
        let env = self.meeting_env();
        if let Some(why) = self.notes_pause_reason() {
            let first = self
                .meetings
                .notes
                .iter_mut()
                .find(|n| n.id == id)
                .is_some_and(|n| n.wait.replace(why.clone()).as_deref() != Some(why.as_str()));
            if first {
                if let Ok(f) = MeetingFile::read(&env.layout.meeting_dir(id)) {
                    self.meetings.state_event(&f, false);
                }
                self.meeting_flush();
            }
            return;
        }
        let dir = env.layout.meeting_dir(id);
        let Ok(mut file) = MeetingFile::read(&dir) else {
            self.meetings
                .notes_fail(&env, id, "cannot read meeting.json".into());
            return self.meeting_flush();
        };
        let media = env.media.as_ref().map(|m| m.lock().settings().clone());
        let lead = self.registry.get(LEAD_ID).cloned();
        let provider = media
            .as_ref()
            .and_then(|s| s.notes_provider.clone())
            .filter(|p| !p.trim().is_empty())
            .or_else(|| lead.as_ref().map(|l| l.provider.clone()));
        let model = media
            .as_ref()
            .and_then(|s| s.notes_model.clone())
            .filter(|m| !m.trim().is_empty())
            .or_else(|| lead.as_ref().map(|l| l.model.clone()));
        let req = SpawnRequest {
            objective: brief(&dir, &file, &self.layout.tasks(), &self.layout.board_md()),
            cwd: self.layout.project().to_path_buf(),
            name: Some(TEMP_NAME.into()),
            provider: provider.clone(),
            command: None,
            model: model.clone(),
            isolate: Some(false),
            token_cap: None,
            skip_permissions: None,
        };
        let snap = tasks_snapshot(&self.layout.tasks());
        // Started by a user action (or the app), so neither the temps switch nor the cap apply.
        match self.start_temp(&req, USER) {
            Ok(info) => {
                let temp = info
                    .get("tempId")
                    .and_then(|t| t.as_str())
                    .unwrap_or_default()
                    .to_owned();
                if let Some(n) = self.meetings.notes.iter_mut().find(|n| n.id == id) {
                    n.temp = Some(temp.clone());
                    n.started = Some(Instant::now());
                    n.wait = None;
                    n.tasks_snap = Some(snap);
                }
                file.notes.temp = Some(temp.clone());
                file.notes.provider = provider.clone();
                file.notes.model = model.clone();
                self.meetings.save(&dir, &file);
                self.meetings.log(
                    EventKind::MeetingNotes,
                    json!({ "meeting": id, "started": true, "temp": temp,
                            "provider": provider, "model": model }),
                );
                self.meetings.state_event(&file, false);
            }
            Err(e) => {
                self.meetings
                    .notes_fail(&env, id, format!("cannot start the notes agent: {e}"))
            }
        }
        self.meeting_flush();
    }

    /// `MeetingStopStep` while the notes are written (M10-5): the temp is torn down (its end fails
    /// the step), or, when it has not started yet, the waiting entry is dropped and the step fails.
    /// Returns `false` when this meeting has no notes run.
    pub(crate) fn notes_stop(&mut self, id: &str) -> bool {
        let Some(run) = self.meetings.notes.iter().find(|n| n.id == id) else {
            return false;
        };
        match run.temp.clone() {
            Some(temp) => {
                self.teardown_start(&temp, "stopped", crate::teardown::TeardownOnDone::None);
            }
            None => {
                let env = self.meeting_env();
                self.meetings
                    .notes_fail(&env, id, "stopped by the user".into());
            }
        }
        self.meeting_flush();
        true
    }

    /// A temp was torn down (`remove_temp`): when it was a notes temp, the step ends.
    pub(crate) fn notes_temp_ended(&mut self, temp: &str, why: &str) {
        let Some(id) = self
            .meetings
            .notes
            .iter()
            .find(|n| n.temp.as_deref() == Some(temp))
            .map(|n| n.id.clone())
        else {
            return;
        };
        // the notes temp changes neither tasks.json nor board.md (F18.7b): put the file back
        let snap = self
            .meetings
            .notes
            .iter_mut()
            .find(|n| n.id == id)
            .and_then(|n| n.tasks_snap.take());
        if let Some(snap) = snap {
            if tasks_restore(&self.layout.tasks(), &snap) {
                self.board.last_raw = None;
                self.meetings.log(
                    EventKind::MeetingNotes,
                    json!({ "meeting": id, "tasks_restored": true, "temp": temp }),
                );
            }
        }
        let env = self.meeting_env();
        let result = match why {
            "done" => check_notes(&env.layout.meeting_dir(&id)),
            "timeout" => Err("the notes agent did not finish within 20 minutes".to_owned()),
            "stopped" => Err("the notes agent was stopped".to_owned()),
            other => Err(format!(
                "the notes agent ended ({other}) before it finished"
            )),
        };
        match result {
            Ok(read) => {
                if let Some(title) = self.meetings.notes_ok(&env, &id, &read) {
                    self.notes_post_ready(&id, &title);
                }
            }
            Err(reason) => self.meetings.notes_fail(&env, &id, reason),
        }
        self.meeting_flush();
    }

    /// One post to the You box: "Notes for <title> are ready" (F18.7f).
    fn notes_post_ready(&mut self, id: &str, title: &str) {
        let mut post = Post::new(
            crate::router::APP_SENDER,
            "Agent Monitor",
            vec![USER.to_owned()],
            Tag::Report,
            &format!("Notes for {title} are ready."),
        );
        post.subject = format!("Notes for {title} are ready");
        post.work = Some(format!("meeting:{id}"));
        self.chat_append(post);
    }

    /// `MeetingCreateCard`: the proposal `index` becomes a `todo` card with a ticket key (F18.7c).
    pub(crate) fn notes_create_card(&mut self, id: String, index: usize) {
        let refuse = |me: &mut Floor, why: &str| {
            me.emit(EngineEvent::Meeting(MeetingEvent::Refused {
                reason: why.to_owned(),
            }))
        };
        if !files::valid_id(&id) {
            return refuse(self, "not a meeting");
        }
        let env = self.meeting_env();
        let dir = env.layout.meeting_dir(&id);
        let l = MeetingLayout::at(&dir);
        let (Ok(mut file), Ok(text)) = (
            MeetingFile::read(&dir),
            std::fs::read_to_string(l.notes_md()),
        ) else {
            return refuse(self, "this meeting has no notes");
        };
        let read = meeting::read_proposed_cards(&text);
        let Some(card) = read.cards.get(index).cloned() else {
            return refuse(self, "there is no such proposal");
        };
        file.proposals = proposals_of(&read, &file.proposals);
        if file.proposals[index].card.is_some() {
            return refuse(self, "this card was already created");
        }
        let assignee = Some(card.assignee.trim().to_owned())
            .filter(|a| !a.is_empty() && self.registry.get(a).is_some_and(|r| !r.archived));
        let prefix = self.settings.key_prefix.clone();
        let mut next = self.settings.next_ticket;
        let made = with_board(&self.layout, |b| {
            let key = b.create(
                &prefix,
                &mut next,
                NewCard {
                    title: card.title.clone(),
                    status: Status::Todo,
                    assignee: assignee.clone(),
                    priority: Some(priority_number(&card.priority)),
                    deps: vec![],
                    prd: None,
                },
            )?;
            if let Some(c) = b.card_mut(&key) {
                if !card.detail.trim().is_empty() {
                    c.extra.insert("detail".into(), json!(card.detail));
                }
                c.extra.insert("meeting".into(), json!(id));
                if !card.at.trim().is_empty() {
                    c.extra.insert("meetingAt".into(), json!(card.at));
                }
            }
            Ok((key, true))
        });
        let key = match made {
            Ok(k) => k,
            Err(e) => {
                return self.fault(
                    "board.card_create",
                    None,
                    format!("cannot create the proposed card: {e}"),
                )
            }
        };
        self.settings.next_ticket = next;
        let res = self.settings.save(&self.layout);
        self.note_err("board.settings_save", None, "save the ticket counter", res);
        file.proposals[index].card = Some(key.clone());
        self.meetings.save(&dir, &file);
        let notes = meeting::append_card_created(&text, &key, &card.title);
        if let Err(e) = am_core::fsutil::atomic_write(&l.notes_md(), notes.as_bytes()) {
            self.fault(
                "floor.file_write",
                None,
                format!("cannot write notes.md: {e}"),
            );
        }
        self.log(
            EventKind::MeetingCard,
            None,
            json!({ "meeting": id, "card": key, "index": index }),
        );
        self.board.last_raw = None;
        self.scan_tasks();
        // The page shows the key on the proposal and under "Cards created".
        let mut m = std::mem::take(&mut self.meetings);
        m.open(&env, &id, 0);
        self.meetings = m;
        self.meeting_flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(label: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("am-notes-{}-{label}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_brief_names_the_parts_in_order_and_the_rules() {
        let d = dir("brief");
        let l = MeetingLayout::at(&d);
        std::fs::write(l.transcript_part(1), "a").unwrap();
        std::fs::write(l.transcript_part(2), "b").unwrap();
        let f = MeetingFile {
            title: "Plan".into(),
            started_at: "2026-11-18T09:00:00Z".into(),
            seconds: 3601,
            ..Default::default()
        };
        let b = brief(&d, &f, Path::new("t.json"), Path::new("b.md"));
        let (p1, p2) = (
            b.find("transcript-part-01.md").unwrap(),
            b.find("transcript-part-02.md").unwrap(),
        );
        assert!(p1 < p2);
        assert!(b.contains("2026-11-18") && b.contains("61 min"));
        assert!(!b.contains("suggestions.jsonl"));
        std::fs::write(l.suggestions_jsonl(), "").unwrap();
        let b = brief(&d, &f, Path::new("t.json"), Path::new("b.md"));
        assert!(b.contains("suggestions.jsonl"));
        assert!(!b.contains("Kept from the live suggestions"));
        // F19.5b: what the user pinned is named in the brief
        std::fs::write(
            l.suggestions_jsonl(),
            concat!(
                "{\"type\":\"suggestion\",\"seq\":1,\"t\":75.0,\"kind\":\"info\",\"text\":\"AMN-1 is done.\"}\n",
                "{\"type\":\"suggestion\",\"seq\":2,\"t\":80.0,\"kind\":\"info\",\"text\":\"Not kept.\"}\n",
                "{\"type\":\"mark\",\"seq\":1,\"state\":\"pinned\"}\n"
            ),
        )
        .unwrap();
        let b = brief(&d, &f, Path::new("t.json"), Path::new("b.md"));
        assert!(b.contains("Kept from the live suggestions"));
        assert!(b.contains("AMN-1 is done.") && !b.contains("Not kept."));
    }

    #[test]
    fn the_check_needs_the_file_and_every_section() {
        let d = dir("check");
        assert_eq!(
            check_notes(&d).unwrap_err(),
            "notes.md was not written".to_owned()
        );
        std::fs::write(
            d.join("notes.md"),
            "## Summary
x
",
        )
        .unwrap();
        assert!(check_notes(&d).unwrap_err().contains("Decisions"));
    }

    #[test]
    fn tasks_json_is_put_back_when_the_notes_temp_changed_it() {
        let d = dir("tasks");
        let p = d.join("tasks.json");
        std::fs::write(&p, b"{\"tasks\":[]}").unwrap();
        let snap = tasks_snapshot(&p);
        assert!(!tasks_restore(&p, &snap), "unchanged: nothing to do");
        std::fs::write(&p, b"{\"tasks\":[{\"title\":\"x\"}]}").unwrap();
        assert!(tasks_restore(&p, &snap));
        assert_eq!(std::fs::read(&p).unwrap(), b"{\"tasks\":[]}");
        // a file the temp created where there was none is removed
        let q = d.join("none.json");
        let none = tasks_snapshot(&q);
        std::fs::write(&q, b"x").unwrap();
        assert!(tasks_restore(&q, &none));
        assert!(!q.exists());
    }

    #[test]
    fn priorities_map_to_board_numbers() {
        assert_eq!(
            (
                priority_number("High"),
                priority_number("low"),
                priority_number("?")
            ),
            (1, 3, 2)
        );
    }

    /// M10-R3 (retest): a temp that deletes `tasks.json` gets the old file back, and an unchanged
    /// file is left alone (its bytes and nothing is rewritten).
    #[test]
    fn tasks_json_deleted_by_the_notes_temp_comes_back() {
        let d = dir("tasks-del");
        let p = d.join("tasks.json");
        std::fs::write(&p, b"{\"tasks\":[{\"title\":\"keep\"}]}").unwrap();
        let snap = tasks_snapshot(&p);
        std::fs::remove_file(&p).unwrap();
        assert!(tasks_restore(&p, &snap));
        assert_eq!(
            std::fs::read(&p).unwrap(),
            b"{\"tasks\":[{\"title\":\"keep\"}]}"
        );
        // nothing there before, nothing there after: no change
        let q = d.join("never.json");
        let none = tasks_snapshot(&q);
        assert!(none.is_none());
        assert!(!tasks_restore(&q, &none));
        assert!(!q.exists());
    }
}
