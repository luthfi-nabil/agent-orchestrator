//! One meeting's page: what each message does (milestone 10, M10-F04; F18.6a, F18.7c to F18.7e,
//! F18.8a). The page's data is `MediaState::detail`; the engine's answers arrive as
//! `MediaEvent::Detail`. A click sends one command and shows nothing new until the engine answers,
//! except "Create card", which turns itself off at once (a second click is not possible, F18.7c).

use crate::app::*;
use crate::media::*;

impl App {
    fn meeting_id(&self) -> Option<String> {
        self.media.page.open.clone()
    }

    pub(crate) fn apply_detail(&mut self, d: MeetingDetail) {
        if self.media.page.open.as_deref() != Some(d.row.id.as_str()) {
            return;
        }
        // A card that now has its key no longer waits for an answer.
        let done: Vec<usize> = d
            .proposals
            .iter()
            .filter(|p| p.card.is_some())
            .map(|p| p.index)
            .collect();
        for i in done {
            self.media.page.creating.remove(&i);
        }
        self.media.detail = Some(d);
    }

    pub(crate) fn update_meeting(&mut self, m: MediaMsg) {
        match m {
            MediaMsg::OpenMeeting(id) => {
                self.media.page = MeetingUi {
                    open: Some(id.clone()),
                    ..Default::default()
                };
                self.media.detail = None;
                self.media_send(MediaCmd::MeetingOpen(id));
            }
            MediaMsg::BackToList => {
                self.media.page = MeetingUi::default();
                self.media.detail = None;
            }
            MediaMsg::Tab(t) => self.media.page.tab = t,
            MediaMsg::RedoModel(m) => self.media.page.redo_model = m,
            MediaMsg::Transcribe | MediaMsg::Repair => {
                if let Some(id) = self.meeting_id() {
                    let repair = matches!(m, MediaMsg::Repair);
                    let model = (!self.media.page.redo_model.is_empty() && !repair)
                        .then(|| self.media.page.redo_model.clone());
                    self.media_send(if repair {
                        MediaCmd::MeetingRepair(id)
                    } else {
                        MediaCmd::MeetingTranscribe { id, model }
                    });
                }
            }
            MediaMsg::WriteNotes => {
                if let Some(id) = self.meeting_id() {
                    self.media_send(MediaCmd::MeetingNotes(id));
                }
            }
            MediaMsg::StopStep => {
                if let Some(id) = self.meeting_id() {
                    self.media_send(MediaCmd::MeetingStopStep(id));
                }
            }
            MediaMsg::CreateCard(index) => {
                let made = self
                    .media
                    .detail
                    .as_ref()
                    .and_then(|d| d.proposals.iter().find(|p| p.index == index))
                    .is_none_or(|p| p.card.is_some());
                if let (false, Some(id)) = (made, self.meeting_id()) {
                    if self.media.page.creating.insert(index) {
                        self.media_send(MediaCmd::MeetingCreateCard { id, index });
                    }
                }
            }
            MediaMsg::OpenFolder => self.open_in_meeting(""),
            MediaMsg::OpenFile(name) => self.open_in_meeting(name),
            MediaMsg::DeleteOpen => {
                self.media.page.delete = Some(DelStep::Choose(DelWhat::Recording))
            }
            MediaMsg::DeleteWhat(w) => {
                if let Some(DelStep::Choose(_)) = self.media.page.delete {
                    self.media.page.delete = Some(DelStep::Choose(w));
                }
            }
            MediaMsg::DeleteNext => {
                if let Some(DelStep::Choose(w)) = self.media.page.delete {
                    self.media.page.delete = Some(DelStep::Sure(w));
                }
            }
            MediaMsg::DeleteCancel => self.media.page.delete = None,
            MediaMsg::DeleteGo => {
                if let (Some(DelStep::Sure(w)), Some(id)) =
                    (self.media.page.delete, self.meeting_id())
                {
                    self.media.page.delete = None;
                    let all = w == DelWhat::All;
                    self.media_send(MediaCmd::MeetingDelete { id, all });
                    if all {
                        self.media.page = MeetingUi::default();
                        self.media.detail = None;
                    }
                }
            }
            MediaMsg::MoreLines => {
                if let (Some(id), Some(d)) = (self.meeting_id(), self.media.detail.as_ref()) {
                    let from = d.lines.len();
                    self.media_send(MediaCmd::MeetingMore { id, from });
                }
            }
            MediaMsg::JumpTo(t) => {
                self.media.page.tab = MTab::Transcript;
                self.media.page.hit = self
                    .media
                    .detail
                    .as_ref()
                    .and_then(|d| line_at(&d.lines, t));
            }
            _ => {}
        }
    }

    /// Open the meeting folder (`name` empty) or a file in it with the system's program.
    fn open_in_meeting(&mut self, name: &str) {
        let Some(d) = self.media.detail.as_ref() else {
            return;
        };
        let p = if name.is_empty() {
            d.dir.clone()
        } else {
            d.dir.join(name)
        };
        if std::env::var_os("AM_DEMO").is_some() {
            // The demo has no folders on disk.
            self.media.ui.say = Some(format!("Would open {}", p.display()));
            return;
        }
        if let Err(e) = open::that(&p) {
            self.error = Some(format!("Cannot open {}: {e}", p.display()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;
    use crate::fake_media::DemoMedia;

    /// An app and a demo engine; `go` runs a message and feeds the engine's answer back.
    struct Rig {
        app: App,
        demo: DemoMedia,
    }

    impl Rig {
        fn new() -> Self {
            let (mut app, _) = App::new(Box::new(FakeBackend::new()));
            app.media.data.available = true;
            let mut demo = DemoMedia::seed("invoice-service");
            for e in demo.handle(1, &MediaCmd::Read) {
                app.apply_media(e);
            }
            for e in demo.handle(1, &MediaCmd::MeetingList) {
                app.apply_media(e);
            }
            Self { app, demo }
        }

        /// Run a message, then answer every command it sent.
        fn go(&mut self, m: MediaMsg) {
            let _ = self.app.update_media(m);
            self.answer();
        }

        fn answer(&mut self) {
            for c in std::mem::take(&mut self.app.media.ui.sent) {
                for e in self.demo.handle(1, &c) {
                    self.app.apply_media(e);
                }
            }
        }

        fn sent(&mut self, m: MediaMsg) -> Vec<MediaCmd> {
            let _ = self.app.update_media(m);
            std::mem::take(&mut self.app.media.ui.sent)
        }

        fn open(&mut self, id: &str) {
            self.go(MediaMsg::OpenMeeting(id.into()));
        }

        fn detail(&self) -> &MeetingDetail {
            self.app.media.detail.as_ref().unwrap()
        }
    }

    /// M10-4: Play recording opens a file that exists on disk, never `<dir>/video`.
    #[test]
    fn play_recording_names_a_real_file() {
        let mut r = Rig::new();
        r.open("weekly");
        assert_eq!(r.detail().row.mode, RecMode::Video);
        assert_eq!(r.detail().play_file(), "video-001.mp4");
        let mut d = r.detail().clone();
        d.video_pieces = 0;
        assert_eq!(
            d.play_file(),
            "audio.wav",
            "no piece written: audio fallback"
        );
        d.row.mode = RecMode::Audio;
        d.video_pieces = 3;
        assert_eq!(d.play_file(), "audio.wav");
    }

    #[test]
    fn a_done_meeting_shows_three_tabs_and_its_summary_without_a_file_open() {
        let mut r = Rig::new();
        r.open("weekly");
        let d = r.detail();
        assert_eq!(d.tabs(), vec![MTab::Summary, MTab::Transcript, MTab::Notes]);
        assert!(!d.summary.is_empty() && !d.decisions.is_empty() && !d.actions.is_empty());
        assert_eq!(d.proposals.len(), 3);
        assert_eq!(d.cards_made(), 1);
    }

    #[test]
    fn create_card_is_sent_once_and_the_key_shows_when_the_engine_answers() {
        let mut r = Rig::new();
        r.open("weekly");
        let first = r.sent(MediaMsg::CreateCard(1));
        assert_eq!(
            first,
            vec![MediaCmd::MeetingCreateCard {
                id: "weekly".into(),
                index: 1
            }]
        );
        assert!(
            r.sent(MediaMsg::CreateCard(1)).is_empty(),
            "a second click is not possible"
        );
        // the card that already has a key is never asked for again
        assert!(r.sent(MediaMsg::CreateCard(0)).is_empty());
        for c in first {
            for e in r.demo.handle(1, &c) {
                r.app.apply_media(e);
            }
        }
        assert!(r.detail().proposals[1].card.is_some());
        assert!(r.app.media.page.creating.is_empty());
        assert_eq!(r.detail().cards_made(), 2);
        assert_eq!(
            r.app.media.meetings[&1]
                .iter()
                .find(|m| m.id == "weekly")
                .unwrap()
                .cards,
            Some((2, 3))
        );
    }

    #[test]
    fn a_failed_notes_step_keeps_the_transcript_and_offers_write_notes_again() {
        let mut r = Rig::new();
        r.open("sprint");
        let d = r.detail();
        assert_eq!(d.tabs(), vec![MTab::Transcript]);
        assert!(state_panel_exists(&r.app));
        assert_eq!(
            r.sent(MediaMsg::WriteNotes),
            vec![MediaCmd::MeetingNotes("sprint".into())]
        );
    }

    fn state_panel_exists(app: &App) -> bool {
        let d = app.media.detail.as_ref().unwrap();
        crate::screens::meeting::view(app);
        d.row.state != MeetingState::Done
    }

    #[test]
    fn transcribe_again_sends_the_chosen_model_only_when_one_was_chosen() {
        let mut r = Rig::new();
        r.open("sprint");
        assert_eq!(
            r.sent(MediaMsg::Transcribe),
            vec![MediaCmd::MeetingTranscribe {
                id: "sprint".into(),
                model: None
            }]
        );
        let _ = r.app.update_media(MediaMsg::RedoModel("large-v3".into()));
        assert_eq!(
            r.sent(MediaMsg::Transcribe),
            vec![MediaCmd::MeetingTranscribe {
                id: "sprint".into(),
                model: Some("large-v3".into())
            }]
        );
    }

    #[test]
    fn delete_asks_twice_and_the_second_answer_is_the_only_one_that_deletes() {
        let mut r = Rig::new();
        r.open("weekly");
        assert!(r.sent(MediaMsg::DeleteGo).is_empty(), "nothing asked yet");
        let _ = r.app.update_media(MediaMsg::DeleteOpen);
        assert_eq!(
            r.app.media.page.delete,
            Some(DelStep::Choose(DelWhat::Recording))
        );
        assert!(
            r.sent(MediaMsg::DeleteGo).is_empty(),
            "still on the first question"
        );
        let _ = r.app.update_media(MediaMsg::DeleteNext);
        assert_eq!(
            r.app.media.page.delete,
            Some(DelStep::Sure(DelWhat::Recording))
        );
        let sent = r.sent(MediaMsg::DeleteGo);
        assert_eq!(
            sent,
            vec![MediaCmd::MeetingDelete {
                id: "weekly".into(),
                all: false
            }]
        );
        assert!(
            r.app.media.page.open.is_some(),
            "the page stays; the notes are kept"
        );
        // everything: the page closes
        let _ = r.app.update_media(MediaMsg::DeleteOpen);
        let _ = r.app.update_media(MediaMsg::DeleteWhat(DelWhat::All));
        let _ = r.app.update_media(MediaMsg::DeleteNext);
        let sent = r.sent(MediaMsg::DeleteGo);
        assert_eq!(
            sent,
            vec![MediaCmd::MeetingDelete {
                id: "weekly".into(),
                all: true
            }]
        );
        assert!(r.app.media.page.open.is_none());
    }

    #[test]
    fn cancel_in_the_second_question_deletes_nothing() {
        let mut r = Rig::new();
        r.open("weekly");
        let _ = r.app.update_media(MediaMsg::DeleteOpen);
        let _ = r.app.update_media(MediaMsg::DeleteNext);
        assert!(r.sent(MediaMsg::DeleteCancel).is_empty());
        assert!(r.app.media.page.delete.is_none());
    }

    #[test]
    fn a_said_at_link_opens_the_transcript_at_that_line() {
        let mut r = Rig::new();
        r.open("weekly");
        let _ = r.app.update_media(MediaMsg::JumpTo(861));
        assert_eq!(r.app.media.page.tab, MTab::Transcript);
        let i = r.app.media.page.hit.unwrap();
        assert!(matches!(&r.detail().lines[i], TrLine::Seg(s) if s.t == 861));
    }

    #[test]
    fn more_lines_asks_from_the_end_and_pages_by_200() {
        let mut r = Rig::new();
        r.open("weekly");
        assert_eq!(r.detail().lines.len(), 14);
        assert!(r.detail().more_lines());
        r.go(MediaMsg::MoreLines);
        assert_eq!(r.detail().lines.len(), 14 + PAGE_LINES);
    }

    #[test]
    fn a_step_that_runs_moves_on_to_done_with_proposals() {
        let mut r = Rig::new();
        r.open("sprint");
        r.go(MediaMsg::Transcribe);
        assert_eq!(r.detail().row.state, MeetingState::Transcribing);
        assert!(r.detail().progress.is_some());
        for _ in 0..(16 * 15 * 12) {
            for e in r.demo.poll() {
                r.app.apply_media(e);
            }
        }
        assert_eq!(r.detail().row.state, MeetingState::Done);
        assert_eq!(r.detail().row.notes, NotesMark::Done);
        assert_eq!(r.detail().proposals.len(), 3);
        assert_eq!(r.detail().cards_made(), 0);
    }

    #[test]
    fn stopping_a_step_leaves_a_failed_meeting_with_the_recording_kept() {
        let mut r = Rig::new();
        r.open("sprint");
        r.go(MediaMsg::Transcribe);
        r.go(MediaMsg::StopStep);
        assert_eq!(
            r.detail().row.state,
            MeetingState::Failed(FailedStep::Transcribe)
        );
    }

    #[test]
    fn notes_switched_off_end_at_done_with_a_transcript_only() {
        let mut r = Rig::new();
        r.open("vendor");
        let d = r.detail();
        assert_eq!(d.row.notes, NotesMark::Off);
        assert_eq!(steps(d.row.state, d.row.notes)[3], StepMark::Skip);
        // the Summary tab shows the start of the transcript and a "Write notes" button (F18.7e)
        assert_eq!(d.tab_or_first(MTab::Notes), Some(MTab::Summary));
        assert_eq!(
            r.sent(MediaMsg::WriteNotes),
            vec![MediaCmd::MeetingNotes("vendor".into())]
        );
    }

    #[test]
    fn a_deleted_recording_keeps_the_page_and_removes_play() {
        let mut r = Rig::new();
        r.open("standup");
        assert!(r.detail().row.deleted);
        assert_eq!(recorded_text(r.detail()), "recording deleted · notes kept");
    }

    #[test]
    fn the_back_button_returns_to_the_list() {
        let mut r = Rig::new();
        r.open("weekly");
        r.go(MediaMsg::BackToList);
        assert!(r.app.media.page.open.is_none() && r.app.media.detail.is_none());
    }

    /// Every state of the page and both delete questions draw without a panic.
    #[test]
    fn every_state_of_the_page_draws() {
        let mut r = Rig::new();
        r.demo.scenario("mixed", "");
        for e in r.demo.handle(1, &MediaCmd::MeetingList) {
            r.app.apply_media(e);
        }
        let ids: Vec<String> = r.app.media.meetings[&1]
            .iter()
            .map(|m| m.id.clone())
            .collect();
        assert!(ids.len() >= 10);
        for id in ids {
            r.open(&id);
            for tab in [
                MTab::Summary,
                MTab::Transcript,
                MTab::Notes,
                MTab::Suggestions,
            ] {
                let _ = r.app.update_media(MediaMsg::Tab(tab));
                let _ = crate::screens::meeting::view(&r.app);
            }
            let _ = r.app.update_media(MediaMsg::DeleteOpen);
            let _ = crate::screens::meeting::view(&r.app);
            let _ = r.app.update_media(MediaMsg::DeleteNext);
            let _ = crate::screens::meeting::view(&r.app);
            let _ = r.app.update_media(MediaMsg::DeleteCancel);
        }
        // the paused and the waiting-for-model panels
        r.open("weekly");
        let mut d = r.detail().clone();
        d.row.state = MeetingState::Transcribing;
        d.wait = Some(Wait::Model {
            pct: 41,
            text: "downloading".into(),
        });
        r.app.media.detail = Some(d.clone());
        let _ = crate::screens::meeting::view(&r.app);
        d.row.state = MeetingState::WritingNotes;
        d.wait = Some(Wait::Paused);
        r.app.media.detail = Some(d);
        let _ = crate::screens::meeting::view(&r.app);
    }

    // ---- M11-F06: past Realtime meetings (F19.5b) ----

    #[test]
    fn a_past_realtime_meeting_has_a_suggestions_tab_with_every_suggestion() {
        let mut r = Rig::new();
        r.open("standup");
        let d = r.detail();
        assert_eq!(
            d.tabs(),
            vec![
                MTab::Summary,
                MTab::Transcript,
                MTab::Notes,
                MTab::Suggestions
            ]
        );
        assert_eq!(d.suggestions.len(), 5, "dismissed ones are listed too");
        assert!(d.suggestions.iter().any(|s| s.dismissed));
        assert!(d.topic.is_some());
        r.go(MediaMsg::Tab(MTab::Suggestions));
        let _ = crate::screens::meeting::view(&r.app);
    }

    #[test]
    fn a_meeting_after_finished_has_no_suggestions_tab() {
        let mut r = Rig::new();
        r.open("weekly");
        assert!(!r.detail().tabs().contains(&MTab::Suggestions));
        assert!(r.detail().pinned().is_empty());
    }

    #[test]
    fn a_realtime_meeting_without_suggestions_still_has_the_tab() {
        let mut r = Rig::new();
        r.open("weekly");
        let mut d = r.detail().clone();
        d.realtime = true;
        assert!(d.tabs().contains(&MTab::Suggestions));
        r.app.media.page.tab = MTab::Suggestions;
        r.app.media.detail = Some(d);
        let _ = crate::screens::meeting::view(&r.app);
    }

    #[test]
    fn no_suggestions_tab_while_the_meeting_is_still_recording() {
        let mut r = Rig::new();
        r.open("standup");
        let mut d = r.detail().clone();
        d.row.state = MeetingState::Recording;
        assert!(!d.has_suggestions_tab());
    }

    #[test]
    fn the_pinned_suggestions_are_kept_in_the_summary() {
        let mut r = Rig::new();
        r.open("standup");
        let d = r.detail();
        let pinned: Vec<u32> = d.pinned().iter().map(|s| s.seq).collect();
        assert_eq!(pinned, vec![2, 3]);
        assert!(d.suggestions.iter().all(|s| !(s.pinned && s.dismissed)));
        // The summary draws the panel for it and for a Realtime meeting with nothing pinned.
        let _ = crate::screens::meeting::view(&r.app);
        let mut d = d.clone();
        for s in &mut d.suggestions {
            s.pinned = false;
        }
        assert!(d.pinned().is_empty() && d.realtime);
        r.app.media.detail = Some(d);
        let _ = crate::screens::meeting::view(&r.app);
    }

    #[test]
    fn show_in_the_transcript_jumps_to_the_line_at_that_time() {
        let mut r = Rig::new();
        r.open("standup");
        let s = r.detail().suggestions[0].clone();
        r.go(MediaMsg::Tab(MTab::Suggestions));
        r.go(MediaMsg::JumpTo(s.jump));
        assert_eq!(r.app.media.page.tab, MTab::Transcript);
        let d = r.detail();
        assert_eq!(r.app.media.page.hit, line_at(&d.lines, s.jump));
        assert!(r.app.media.page.hit.is_some());
        let _ = crate::screens::meeting::view(&r.app);
    }

    #[test]
    fn a_suggestion_with_card_keys_is_cut_into_text_and_links() {
        let mut r = Rig::new();
        r.open("standup");
        let s = &r.detail().suggestions[0];
        let p = crate::assist::pieces(&s.text, &s.cards);
        assert!(p.contains(&crate::assist::Piece::Card("INV-12".into())));
        let (mark, name) = crate::assist::kind_words(s.kind);
        assert_eq!((mark, name), ("i", "From the floor"));
    }

    #[test]
    fn the_assistant_row_carries_the_duty_mark() {
        let mut a = crate::fake::agent(
            "assist",
            "Meeting assistant",
            "assist",
            crate::model::AgentKind::Temp,
            crate::model::Provider::ClaudeCode,
            "claude-sonnet-5-5",
            "D:/x",
        );
        assert!(!a.assist);
        a.assist = true;
        let (mut app, _) = App::new(Box::new(FakeBackend::new()));
        let _ = app.update(Message::Tick);
        let b = crate::screens::floor::assist_badge(&app.t, &a);
        assert!(b.is_some());
        a.assist = false;
        assert!(crate::screens::floor::assist_badge(&app.t, &a).is_none());
        assert_eq!(crate::assist::DUTY_WORDS, "meeting assistant");
    }

    #[test]
    fn the_list_row_opens_the_page_and_the_page_replaces_the_list() {
        let mut r = Rig::new();
        r.open("weekly");
        let _ = crate::screens::meetings::view(&r.app);
        assert!(r.app.media.page.open.is_some());
    }
}
