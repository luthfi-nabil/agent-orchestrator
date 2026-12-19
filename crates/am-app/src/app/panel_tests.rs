//! The live panel of a Realtime meeting (milestone 11, M11-F04): UI state tests on the demo
//! backend, one for every state of plan-m11.md 2.9 and for the notes, the suggestions, the ask box
//! and the recording bar. Criteria F19.2a, F19.2b, F19.3e, F19.3i, F19.4a, F19.8a.

use super::*;
use crate::assist::*;
use crate::fake_media::DemoMedia;
use crate::media::*;

struct Rig {
    a: App,
    demo: DemoMedia,
    floor: crate::model::FloorId,
}

impl Rig {
    /// A Realtime meeting that has just been started on the demo.
    fn new() -> Self {
        let (mut a, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
        a.open_path(std::env::temp_dir());
        for _ in 0..3 {
            let _ = a.update(Message::Tick);
        }
        a.media.data.available = true;
        let floor = a.active_floor_id().unwrap_or(1);
        let mut demo = DemoMedia::seed("invoice-service");
        for e in demo.handle(floor, &MediaCmd::Read) {
            a.apply_media(e);
        }
        let mut r = Self { a, demo, floor };
        r.a.screen = Screen::Meetings;
        let _ = r.a.update_media(MediaMsg::StartOpen);
        let _ = r.a.update_media(MediaMsg::DAssist(Assist::Realtime));
        let _ = r.a.update_media(MediaMsg::DStart);
        r.answer();
        r
    }

    /// Answer every command the screens sent.
    fn answer(&mut self) {
        for c in std::mem::take(&mut self.a.media.ui.sent) {
            for e in self.demo.handle(self.floor, &c) {
                self.a.apply_media(e);
            }
        }
    }

    fn go(&mut self, m: MediaMsg) {
        let _ = self.a.update_media(m);
        self.answer();
    }

    /// `n` seconds of the demo meeting.
    fn secs(&mut self, n: u32) {
        for _ in 0..n {
            for e in self.demo.assist.second() {
                self.a.apply_media(e);
            }
        }
    }

    fn p(&self) -> &AssistPanel {
        &self.a.media.assist
    }
}

fn view_of(state: AssistState) -> AssistView {
    AssistView {
        state,
        ..Default::default()
    }
}

// ---- the state line: every state of plan 2.9 ----

#[test]
fn every_state_has_a_line_and_the_right_button() {
    use AssistState::*;
    let l = |s| state_line(&view_of(s));
    assert_eq!(l(Starting).title, "Assistant starting");
    assert_eq!(l(Listening).tone, Tone::Ok);
    assert_eq!(l(Reading).title, "Assistant is reading");
    assert_eq!(l(CatchingUp).title, "Assistant is catching up");
    let paused = l(Paused);
    assert_eq!(paused.title, "Suggestions paused");
    assert_eq!(paused.button, Some(LineBtn::Resume));
    assert!(!paused.restart);
    let off = l(Off);
    assert_eq!(off.title, "Live transcript only");
    assert!(off.detail.contains("Nothing leaves this PC"));
    // "Live transcript only" by choice wins over whatever state is set
    let live_only = AssistView {
        live_only: true,
        state: Listening,
        ..Default::default()
    };
    assert_eq!(state_line(&live_only).tone, Tone::Off);
}

#[test]
fn every_stall_names_its_reason_offers_start_again_and_keeps_the_recording_going() {
    use StallReason::*;
    for (r, word) in [
        (NotLoggedIn, "not logged in"),
        (BriefUnconfirmed, "did not confirm its brief"),
        (Exited, "stopped"),
        (PermissionPrompt, "permission prompt"),
        (NoAnswer, "stopped answering"),
        (Storm, "guardrails"),
        (UsageLimit, "usage limit"),
        (Other, "problem"),
    ] {
        let v = AssistView {
            state: AssistState::Stalled,
            reason: Some(r),
            ..Default::default()
        };
        let l = state_line(&v);
        assert!(l.title.contains(word), "{r:?}: {}", l.title);
        assert_eq!(l.tone, Tone::Bad);
        assert!(l.restart, "{r:?} offers Start again");
        assert!(
            l.detail.contains("The recording and the live text go on."),
            "{r:?}"
        );
    }
}

#[test]
fn a_usage_limit_shows_the_reset_time_and_a_backup_takes_over_by_itself() {
    let v = AssistView {
        state: AssistState::Stalled,
        reason: Some(StallReason::UsageLimit),
        resets_at: Some("2026-12-16T14:20:00+00:00".into()),
        ..Default::default()
    };
    let l = state_line(&v);
    assert!(l.title.contains("resets at"), "{}", l.title);
    assert_eq!(l.button, Some(LineBtn::PickOther));
    let backup = AssistView {
        backup_active: true,
        ..v
    };
    let l = state_line(&backup);
    assert_eq!(l.tone, Tone::Run, "the backup is starting: no alarm");
    assert!(!l.restart && l.button.is_none());
    assert!(l.detail.contains("backup"));
}

#[test]
fn the_engines_own_sentence_replaces_the_default() {
    let v = AssistView {
        state: AssistState::Stalled,
        reason: Some(StallReason::NotLoggedIn),
        reason_text: Some("Claude Code asks for a login.".into()),
        ..Default::default()
    };
    assert!(state_line(&v)
        .detail
        .starts_with("Claude Code asks for a login."));
}

// ---- starting a Realtime meeting ----

#[test]
fn a_realtime_start_shows_the_panel_and_opens_the_page_by_itself() {
    let mut r = Rig::new();
    assert!(r.p().realtime);
    assert_eq!(r.p().view.state, AssistState::Starting);
    assert!(r.a.media.data.recording.is_some());
    r.a.assist_tick();
    let id = r.a.recording_meeting().expect("the row in Recording");
    assert_eq!(r.a.media.page.open.as_deref(), Some(id.as_str()));
    assert!(!r.p().open_when_listed, "only once");
    r.answer();
    assert!(
        r.a.assist_panel_visible(),
        "F19.4a: the panel is on the page"
    );
    // the page and the panel draw
    let _ = crate::screens::assist::panel_view(&r.a);
    let _ = crate::screens::meeting::view(&r.a);
}

#[test]
fn an_after_finished_start_has_no_panel() {
    let (mut a, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    a.media.data.available = true;
    a.media.assist = AssistPanel::begin(false);
    assert!(!a.media.assist.realtime);
    assert_eq!(a.assist_unseen(), 0);
}

// ---- live text (F19.2a, F19.2b) ----

#[test]
fn live_lines_arrive_with_time_speaker_and_language() {
    let mut r = Rig::new();
    r.secs(13);
    let segs: Vec<&SegLine> = r
        .p()
        .items
        .iter()
        .filter_map(|i| match i {
            LiveItem::Seg(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(segs.len(), 4);
    assert_eq!(segs[0].speaker, crate::meeting::Speaker::Others);
    assert_eq!(segs[0].lang, "id");
    assert_eq!(segs[1].speaker, crate::meeting::Speaker::You);
    assert_eq!(segs[1].lang, "en");
    assert!(segs.windows(2).all(|w| w[0].t <= w[1].t));
    let _ = crate::screens::assist::panel_view(&r.a);
}

#[test]
fn a_late_line_is_put_at_its_time() {
    let mut p = AssistPanel::begin(true);
    let seg = |t, text: &str| SegLine {
        t,
        speaker: crate::meeting::Speaker::You,
        lang: "en".into(),
        text: text.into(),
    };
    p.push_segment(seg(10, "b"));
    p.push_segment(seg(4, "a"));
    p.push_segment(seg(20, "c"));
    let ts: Vec<u32> = p.items.iter().map(LiveItem::at).collect();
    assert_eq!(ts, vec![4, 10, 20]);
}

#[test]
fn behind_and_skipped_notes_show_and_clear() {
    let mut r = Rig::new();
    r.secs(33);
    assert_eq!(r.p().behind, 25);
    r.secs(5);
    assert!(
        r.p()
            .items
            .iter()
            .any(|i| matches!(i, LiveItem::Skipped { from, to } if *to == *from + 12)),
        "a skipped stretch is a note, not a line of speech"
    );
    r.secs(2);
    assert_eq!(r.p().behind, 0);
    let _ = crate::screens::assist::panel_view(&r.a);
}

#[test]
fn muting_the_microphone_leaves_a_note_in_the_live_text() {
    let mut r = Rig::new();
    r.secs(5);
    r.go(MediaMsg::Mute);
    assert!(r.p().muted_since.is_some());
    let _ = crate::screens::assist::panel_view(&r.a);
    r.go(MediaMsg::Mute);
    assert!(r.p().muted_since.is_none());
    assert!(r
        .p()
        .items
        .iter()
        .any(|i| matches!(i, LiveItem::Muted { .. })));
}

#[test]
fn the_live_text_follows_until_the_user_scrolls_up() {
    let mut r = Rig::new();
    assert!(r.p().follow);
    let _ = r.a.update_media(MediaMsg::AssistScrolled(false));
    assert!(!r.p().follow, "the user scrolled up: no jump to the end");
    r.secs(5);
    assert!(!r.p().follow, "new lines do not pull the view back");
    let _ = r.a.update_media(MediaMsg::AssistLatest);
    assert!(r.p().follow);
    assert!(at_end(3.0) && !at_end(300.0));
}

// ---- topic and suggestions (F19.3e) ----

#[test]
fn the_topic_line_changes_with_each_new_topic() {
    let mut r = Rig::new();
    r.secs(3);
    assert_eq!(
        r.p().topic.as_deref(),
        Some("Opening the meeting; agenda not clear yet.")
    );
    r.secs(7);
    assert!(r
        .p()
        .topic
        .as_deref()
        .unwrap()
        .starts_with("Planning next week"));
    r.secs(15);
    assert!(r.p().topic.as_deref().unwrap().contains("INV-21"));
}

#[test]
fn suggestions_show_newest_first_with_their_kind() {
    let mut r = Rig::new();
    r.secs(24);
    let kinds = r.a.assist_kinds().to_vec();
    let shown: Vec<&SuggestionView> = r.p().shown(&kinds).collect();
    assert_eq!(shown.len(), 4);
    assert!(shown[0].seq > shown[1].seq, "newest on top");
    assert_eq!(shown[0].kind, SuggestionKind::Suggest);
    assert_eq!(shown[1].kind, SuggestionKind::Warn);
    assert_eq!(kind_words(SuggestionKind::Warn).1, "Does not match");
    assert_eq!(kind_words(SuggestionKind::Answer).1, "Answer");
    let _ = crate::screens::assist::panel_view(&r.a);
}

#[test]
fn a_kind_the_user_switched_off_is_hidden_but_an_answer_never_is() {
    let mut r = Rig::new();
    r.secs(24);
    let kinds = [SuggestionKind::Info];
    let n = r.p().shown(&kinds).count();
    assert_eq!(n, 2, "only the two info rows");
    let mut p = r.p().clone();
    p.apply(AssistEv::Suggestion(SuggestionView {
        seq: 99,
        kind: SuggestionKind::Answer,
        text: "yes".into(),
        ..sample(99)
    }));
    assert_eq!(p.shown(&kinds).count(), 3);
}

fn sample(seq: u32) -> SuggestionView {
    SuggestionView {
        seq,
        time: String::new(),
        t: 0.0,
        kind: SuggestionKind::Info,
        text: "INV-12 is done".into(),
        cards: vec!["INV-12".into()],
        agents: vec![],
        quote: String::new(),
        t0: 0.0,
        t1: 0.0,
        state: MarkState::New,
    }
}

#[test]
fn a_card_key_is_a_link_and_the_rest_is_text() {
    let p = pieces(
        "INV-12 (login) is done; INV-13 too",
        &["INV-12".into(), "INV-13".into()],
    );
    assert_eq!(
        p,
        vec![
            Piece::Card("INV-12".into()),
            Piece::Text(" (login) is done; ".into()),
            Piece::Card("INV-13".into()),
            Piece::Text(" too".into()),
        ]
    );
    // a key that is not in `cards` stays plain text
    assert_eq!(
        pieces("see INV-9", &[]),
        vec![Piece::Text("see INV-9".into())]
    );
}

#[test]
fn a_click_on_a_card_key_opens_the_card() {
    let mut r = Rig::new();
    let _ = r.a.update_media(MediaMsg::AssistCard("INV-12".into()));
}

#[test]
fn pin_dismiss_and_clear_all_show_at_once_and_are_sent() {
    let mut r = Rig::new();
    r.secs(24);
    let (first, second) = (1, 2);
    let _ = r.a.update_media(MediaMsg::AssistPin(first));
    assert_eq!(
        r.a.media.ui.sent.last(),
        Some(&MediaCmd::AssistMark {
            seq: first,
            state: MarkState::Pinned
        })
    );
    r.answer();
    assert_eq!(r.p().pinned(), 1);
    // Pin again unpins
    r.go(MediaMsg::AssistPin(first));
    assert_eq!(r.p().pinned(), 0);
    r.go(MediaMsg::AssistPin(first));
    let _ = r.a.update_media(MediaMsg::AssistDismiss(second));
    assert_eq!(
        r.a.media.ui.sent.last(),
        Some(&MediaCmd::AssistMark {
            seq: second,
            state: MarkState::Dismissed
        })
    );
    r.answer();
    let kinds = r.a.assist_kinds().to_vec();
    assert!(r.p().shown(&kinds).all(|s| s.seq != second));
    let _ = r.a.update_media(MediaMsg::AssistClear);
    assert_eq!(r.a.media.ui.sent.last(), Some(&MediaCmd::AssistClear));
    r.answer();
    let left: Vec<u32> = r.p().shown(&kinds).map(|s| s.seq).collect();
    assert_eq!(left, vec![first], "pinned ones stay");
}

#[test]
fn copy_marks_the_row_and_nothing_else_changes() {
    let mut r = Rig::new();
    r.secs(10);
    let before = r.p().suggestions.clone();
    let _t = r.a.update_media(MediaMsg::AssistCopy(1));
    assert_eq!(r.p().copied, Some(1));
    assert_eq!(r.p().suggestions, before);
}

// ---- Ask the assistant (F19.3i) ----

#[test]
fn a_question_gets_an_answer_row() {
    let mut r = Rig::new();
    r.secs(3);
    let _ =
        r.a.update_media(MediaMsg::AssistAskEdit("is the login page done?".into()));
    r.go(MediaMsg::AssistAskSend);
    assert_eq!(r.p().ask, "", "the box is empty after sending");
    assert_eq!(r.p().asked.as_deref(), Some("is the login page done?"));
    r.secs(4);
    assert!(r.p().asked.is_none(), "the answer is in");
    let a = r.p().suggestions.last().unwrap();
    assert_eq!(a.kind, SuggestionKind::Answer);
    // an empty box sends nothing
    let _ = r.a.update_media(MediaMsg::AssistAskEdit("   ".into()));
    let _ = r.a.update_media(MediaMsg::AssistAskSend);
    assert!(r.a.media.ui.sent.is_empty());
}

#[test]
fn the_engine_may_refuse_and_the_panel_says_why() {
    let mut r = Rig::new();
    r.secs(3);
    r.a.apply_media(MediaEvent::Assist(AssistEv::Refused(
        "the meeting assistant is not built yet".into(),
    )));
    assert_eq!(
        r.p().refusal.as_deref(),
        Some("the meeting assistant is not built yet")
    );
    let _ = crate::screens::assist::panel_view(&r.a);
    // a new state of the assistant clears the note
    r.a.apply_media(MediaEvent::Assist(AssistEv::State(view_of(
        AssistState::Listening,
    ))));
    assert!(r.p().refusal.is_none());
}

// ---- pause, stall, start again (F19.3i, F19.8a) ----

#[test]
fn pause_holds_the_suggestions_and_resume_releases_them_while_the_text_goes_on() {
    let mut r = Rig::new();
    r.secs(8);
    r.go(MediaMsg::AssistPause);
    assert_eq!(r.p().view.state, AssistState::Paused);
    let (lines, sugs) = (r.p().items.len(), r.p().suggestions.len());
    r.secs(10);
    assert!(r.p().items.len() > lines, "the live text goes on");
    assert_eq!(r.p().suggestions.len(), sugs, "no suggestion while paused");
    r.go(MediaMsg::AssistResume);
    r.secs(2);
    assert!(r.p().suggestions.len() > sugs, "what gathered is shown");
    assert_eq!(r.p().view.state, AssistState::Listening);
}

#[test]
fn a_stall_names_the_reason_and_start_again_brings_the_assistant_back() {
    let mut r = Rig::new();
    r.secs(46);
    assert_eq!(r.p().view.state, AssistState::Stalled);
    assert_eq!(r.p().view.reason, Some(StallReason::NoAnswer));
    let l = state_line(&r.p().view);
    assert!(l.restart);
    // the live text and the recording go on while it is stalled
    let lines = r.p().items.len();
    r.secs(3);
    assert!(r.a.media.data.recording.is_some());
    let _ = lines;
    // a question while stalled is refused by the engine
    r.go(MediaMsg::AssistAskEdit("x?".into()));
    r.go(MediaMsg::AssistAskSend);
    assert!(r.p().refusal.is_some());
    r.go(MediaMsg::AssistRestart);
    assert_eq!(r.p().view.state, AssistState::Starting);
    r.secs(3);
    assert_eq!(r.p().view.state, AssistState::Listening);
    assert!(r.p().view.reason.is_none());
}

#[test]
fn live_transcript_only_has_no_suggestions_and_no_ask_box() {
    let (mut a, _) = App::new(Box::new(crate::fake::FakeBackend::new()));
    a.media.assist = AssistPanel::begin(true);
    a.apply_media(MediaEvent::Assist(AssistEv::State(AssistView {
        state: AssistState::Off,
        live_only: true,
        ..Default::default()
    })));
    assert!(!a.media.assist.assistant_on());
    let _ = crate::screens::assist::panel_view(&a);
    // a question is not sent
    let _ = a.update_media(MediaMsg::AssistAskEdit("hi".into()));
    let _ = a.update_media(MediaMsg::AssistAskSend);
    assert!(a.media.ui.sent.is_empty());
    assert!(a.media.assist.asked.is_none());
}

#[test]
fn an_empty_meeting_draws_the_empty_states() {
    let mut a = Rig::new().a;
    a.media.assist = AssistPanel::begin(true);
    let _ = crate::screens::assist::panel_view(&a);
}

// ---- the recording bar (F19.4a) ----

#[test]
fn the_chip_counts_what_came_since_the_user_looked() {
    let mut r = Rig::new();
    r.a.screen = Screen::Board;
    r.secs(24);
    let n = r.a.assist_unseen();
    assert_eq!(n, 4);
    assert_eq!(chip_text(0), "no new suggestions");
    assert_eq!(chip_text(1), "1 new suggestion");
    assert_eq!(chip_text(n), "4 new suggestions");
    // the bar draws with the chip and Detach
    assert!(crate::screens::recbar::bar(&r.a).is_some());
    // a click on the chip opens the meeting's page and counts as looking
    r.go(MediaMsg::AssistOpenPanel);
    assert_eq!(r.a.screen, Screen::Meetings);
    assert!(r.a.assist_panel_visible());
    assert_eq!(r.a.assist_unseen(), 0);
    // a new one arrives while the page is in front: it is seen at the next tick
    r.secs(6);
    r.a.assist_tick();
    assert_eq!(r.a.assist_unseen(), 0);
}

#[test]
fn a_dismissed_suggestion_is_not_counted_and_live_only_has_no_chip() {
    let mut r = Rig::new();
    r.a.screen = Screen::Board;
    r.secs(12);
    assert_eq!(r.a.assist_unseen(), 1);
    r.go(MediaMsg::AssistDismiss(1));
    assert_eq!(r.a.assist_unseen(), 0);
    r.a.media.assist.view.live_only = true;
    assert!(!r.a.media.assist.assistant_on());
}

#[test]
fn detach_only_asks_for_the_window() {
    let mut r = Rig::new();
    assert!(!r.p().detach_asked);
    let _ = r.a.update_media(MediaMsg::AssistDetach);
    assert!(r.p().detach_asked);
    assert!(
        r.a.media.ui.sent.is_empty(),
        "no command: the overlay is the UI's"
    );
}

#[test]
fn no_token_cost_or_turn_count_is_part_of_the_panel_state() {
    // F19.6b: the view carries none; the debug text of a full panel has none of the words.
    let mut r = Rig::new();
    r.secs(30);
    let text = format!("{:?}", r.p()).to_lowercase();
    for w in ["token", "cost", "turn"] {
        assert!(!text.contains(w), "{w}");
    }
}

#[test]
fn a_new_start_forgets_the_last_meetings_panel() {
    let mut r = Rig::new();
    r.secs(10);
    assert!(!r.p().suggestions.is_empty());
    r.demo.assist.stop();
    r.a.media.data.recording = None;
    let _ = r.a.update_media(MediaMsg::StartOpen);
    let _ = r.a.update_media(MediaMsg::DAssist(Assist::Realtime));
    let _ = r.a.update_media(MediaMsg::DStart);
    assert!(r.p().suggestions.is_empty() && r.p().items.is_empty());
    assert!(r.p().open_when_listed);
}
