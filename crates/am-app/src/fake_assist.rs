//! Demo data for the meeting assist start dialog and settings (`AM_DEMO=1`; milestone 11, M11-F03).
//!
//! Stands in for the engine's assistant (`am-engine\assist.rs`, M11-B04 to B06) so the dialog and
//! the settings group can be built and tested first: it remembers what a start asked for and
//! builds usage-limit readings for the 80 % note. Since M11-F04 it also plays a scripted Realtime
//! meeting for the live panel: live lines, topics, suggestions, a "behind" note, a skipped stretch
//! and a stall, one step per demo second of the recording; it answers Pin, Dismiss, Clear all,
//! Pause, "Ask the assistant" and "Start again" the way the engine will (no rules beyond that).

use crate::assist::{
    resolve, Assist, AssistEv, AssistPick, AssistState, AssistView, MarkState, StallReason,
    SuggestionKind, SuggestionView, SKIPPED_PREFIX,
};
use crate::media::MediaEvent;
use crate::meeting::{SegLine, Speaker};

/// What the demo's last start asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct DemoStart {
    pub assist: Assist,
    /// Provider id and model that get the text; `None` for After finished or live transcript only.
    pub target: Option<(String, String)>,
}

/// The orchestrator of the demo floor.
pub fn demo_orchestrator() -> (String, String) {
    ("claude".to_owned(), "claude-opus-5-5".to_owned())
}

#[derive(Debug, Default)]
pub struct DemoAssist {
    pub last: Option<DemoStart>,
    /// The scripted meeting; `Some` while a Realtime recording runs.
    live: Option<Live>,
}

/// One step of the script.
#[derive(Debug, Clone)]
enum Step {
    Line(Speaker, &'static str, &'static str),
    Skip(u32),
    Topic(&'static str),
    State(AssistState),
    Sug(
        SuggestionKind,
        &'static str,
        &'static [&'static str],
        &'static str,
    ),
    Behind(u32),
    Stall(StallReason),
}

/// The suggestions of a past Realtime meeting (the demo's "Standup"): five of every kind, one
/// pinned, one dismissed, with the last topic (F19.5b).
pub fn past_demo() -> (String, Vec<crate::meeting::PastSug>) {
    use crate::meeting::PastSug;
    use SuggestionKind::*;
    let row =
        |seq: u32, t: u32, kind, text: &str, cards: &[&str], quote: &str, pinned, dismissed| {
            PastSug {
                seq,
                t,
                jump: t.saturating_sub(1),
                kind,
                text: text.into(),
                cards: cards.iter().map(|c| (*c).to_owned()).collect(),
                quote: quote.into(),
                pinned,
                dismissed,
            }
        };
    (
        "Standup: blockers on the invoice screens.".into(),
        vec![
            row(1, 9, Info, "INV-12 (login page) is already done: api-dev finished it on 14 Nov. No need to check it.", &["INV-12"], "we still have to check the login page", false, false),
            row(2, 16, Suggest, "Ask who owns the two-currency invoices; INV-30 has no assignee.", &["INV-30"], "nobody owns that topic", true, false),
            row(3, 23, Warn, "INV-21 is blocked: it waits for your answer in Ask me, so it cannot ship Friday.", &["INV-21"], "can the rounding ship on Friday", true, false),
            row(4, 41, Action, "Follow-up: send the staging logs of the two timeouts.", &[], "I will send the logs", false, false),
            row(5, 55, Answer, "INV-13 is in review with the reviewer agent.", &["INV-13"], "you asked", false, true),
        ],
    )
}

/// The script: (second of the recording, step). The meeting of the mockup, "Weekly sync".
fn script() -> Vec<(u32, Step)> {
    use Step::*;
    use SuggestionKind::*;
    vec![
        (2, State(AssistState::Listening)),
        (2, Topic("Opening the meeting; agenda not clear yet.")),
        (3, Line(Speaker::Others, "id", "Lanjut ke rilis minggu depan. Kita masih harus cek halaman login dulu, kan?")),
        (6, Line(Speaker::You, "en", "I think login is finished, let me confirm.")),
        (7, State(AssistState::Reading)),
        (9, Sug(Info, "INV-12 (login page) is already done: api-dev finished it on 14 Nov. No need to check it.", &["INV-12"], "Kita masih harus cek halaman login dulu, kan?")),
        (9, Topic("Planning next week's release; checking which cards are still open.")),
        (9, State(AssistState::Listening)),
        (10, Line(Speaker::Others, "en", "And who is working on the PDF export screen right now?")),
        (13, Line(Speaker::You, "en", "One of the agents picked it up this morning.")),
        (14, State(AssistState::Reading)),
        (16, Sug(Info, "INV-13 (PDF export screen) is with ui-dev, active now. It went to review this morning.", &["INV-13"], "who is working on the PDF export screen")),
        (16, State(AssistState::Listening)),
        (17, Line(Speaker::Others, "id", "Oke. Pembulatan pajak per baris bisa ikut rilis Jumat?")),
        (20, Line(Speaker::You, "id", "Sebentar, saya cek dulu statusnya.")),
        (21, State(AssistState::Reading)),
        (23, Sug(Warn, "INV-21 (pembulatan pajak per baris) masih blocked: menunggu jawaban Anda di Ask me. Belum bisa rilis Jumat.", &["INV-21"], "Pembulatan pajak per baris bisa ikut rilis Jumat?")),
        (23, Sug(Suggest, "Ask whether the client also wants per-line rounding on credit notes. INV-21 does not say.", &["INV-21"], "")),
        (23, Topic("Can tax rounding (INV-21) ship on Friday? It is blocked.")),
        (23, State(AssistState::Listening)),
        (24, Line(Speaker::Others, "en", "Also the PDF export timed out twice on staging last night. Can somebody send the logs?")),
        (27, Line(Speaker::You, "en", "Yes, I will make sure they get sent today.")),
        (28, State(AssistState::Reading)),
        (30, Sug(Action, "Send the staging logs of the two PDF export timeouts to api-dev today (you said you would).", &[], "I will make sure they get sent today")),
        (30, Topic("Follow-ups: staging logs for the PDF export timeouts.")),
        (30, State(AssistState::Listening)),
        (33, Behind(25)),
        (38, Skip(12)),
        (40, Behind(0)),
        (46, Stall(StallReason::NoAnswer)),
    ]
}

#[derive(Debug)]
struct Live {
    live_only: bool,
    steps: Vec<(u32, Step)>,
    next: usize,
    sec: u32,
    seq: u32,
    paused: bool,
    stalled: bool,
    /// Suggestions that came while paused; shown at "Resume".
    held: Vec<SuggestionView>,
    suggestions: Vec<SuggestionView>,
    /// An answer to a question: due at this second.
    answer: Option<(u32, String)>,
    /// "Start again": back to Listening at this second.
    restart_at: Option<u32>,
    /// Resume: back to Listening at this second.
    resume_at: Option<u32>,
    view: AssistView,
}

fn view(state: AssistState, live_only: bool) -> AssistView {
    AssistView {
        state,
        live_only,
        agent: (!live_only).then(|| "lead".to_owned()),
        ..Default::default()
    }
}

impl Live {
    fn new(live_only: bool) -> Self {
        Self {
            live_only,
            steps: script(),
            next: 0,
            sec: 0,
            seq: 0,
            paused: false,
            stalled: false,
            held: Vec::new(),
            suggestions: Vec::new(),
            answer: None,
            restart_at: None,
            resume_at: None,
            view: view(
                if live_only {
                    AssistState::Off
                } else {
                    AssistState::Starting
                },
                live_only,
            ),
        }
    }

    fn state(&mut self, s: AssistState) -> AssistEv {
        self.view = AssistView {
            state: s,
            reason: None,
            ..view(s, self.live_only)
        };
        AssistEv::State(self.view.clone())
    }

    fn suggestion(
        &mut self,
        kind: SuggestionKind,
        text: &str,
        cards: &[&str],
        quote: &str,
    ) -> SuggestionView {
        self.seq += 1;
        SuggestionView {
            seq: self.seq,
            time: "2026-12-16T10:00:00+07:00".into(),
            t: self.sec as f64,
            kind,
            text: text.into(),
            cards: cards.iter().map(|c| (*c).to_owned()).collect(),
            agents: Vec::new(),
            quote: quote.into(),
            t0: self.sec.saturating_sub(8) as f64,
            t1: self.sec as f64,
            state: MarkState::New,
        }
    }

    fn add(&mut self, s: SuggestionView, out: &mut Vec<MediaEvent>) {
        if self.paused {
            self.held.push(s);
        } else {
            self.suggestions.push(s.clone());
            out.push(MediaEvent::Assist(AssistEv::Suggestion(s)));
        }
    }

    /// One demo second of the recording.
    fn second(&mut self) -> Vec<MediaEvent> {
        self.sec += 1;
        let mut out = Vec::new();
        if let Some(at) = self.restart_at.filter(|&a| a <= self.sec) {
            let _ = at;
            self.restart_at = None;
            self.stalled = false;
            out.push(MediaEvent::Assist(self.state(AssistState::Listening)));
        }
        if let Some(at) = self.resume_at.filter(|&a| a <= self.sec) {
            let _ = at;
            self.resume_at = None;
            for s in std::mem::take(&mut self.held) {
                self.suggestions.push(s.clone());
                out.push(MediaEvent::Assist(AssistEv::Suggestion(s)));
            }
            out.push(MediaEvent::Assist(self.state(AssistState::Listening)));
        }
        if let Some((at, q)) = self.answer.clone() {
            if at <= self.sec && !self.stalled {
                self.answer = None;
                let text = format!("About “{q}”: INV-12 (login page) is in Done since 14 Nov; the Tester passed it the same day.");
                let s = self.suggestion(SuggestionKind::Answer, &text, &["INV-12"], "you asked");
                self.suggestions.push(s.clone());
                out.push(MediaEvent::Assist(AssistEv::Suggestion(s)));
            }
        }
        while self.next < self.steps.len() && self.steps[self.next].0 <= self.sec {
            let (_, step) = self.steps[self.next].clone();
            self.next += 1;
            self.play(step, &mut out);
        }
        out
    }

    fn play(&mut self, step: Step, out: &mut Vec<MediaEvent>) {
        // The live text goes on in every state; the assistant's steps do not.
        let quiet = self.live_only || self.paused || self.stalled;
        match step {
            Step::Line(who, lang, text) => out.push(MediaEvent::LiveLine {
                line: SegLine {
                    t: self.sec,
                    speaker: who,
                    lang: lang.into(),
                    text: text.into(),
                },
                t1: self.sec + 4,
            }),
            Step::Skip(len) => out.push(MediaEvent::LiveLine {
                line: SegLine {
                    t: self.sec,
                    speaker: Speaker::Others,
                    lang: String::new(),
                    text: format!("{SKIPPED_PREFIX}; it is in the final transcript]"),
                },
                t1: self.sec + len,
            }),
            Step::Behind(n) => out.push(MediaEvent::Assist(AssistEv::Behind(n))),
            Step::Topic(t) if !quiet => out.push(MediaEvent::Assist(AssistEv::Topic {
                text: t.into(),
                t: self.sec as f64,
            })),
            Step::State(s) if !quiet => out.push(MediaEvent::Assist(self.state(s))),
            Step::Sug(k, text, cards, quote) if !self.live_only && !self.stalled => {
                let s = self.suggestion(k, text, cards, quote);
                self.add(s, out);
            }
            Step::Stall(r) if !self.live_only && !self.stalled => {
                self.stalled = true;
                self.view = AssistView {
                    state: AssistState::Stalled,
                    reason: Some(r),
                    ..view(AssistState::Stalled, false)
                };
                out.push(MediaEvent::Assist(AssistEv::State(self.view.clone())));
            }
            _ => {}
        }
    }
}

impl DemoAssist {
    /// A start: Realtime resolves the assistant the way the engine does; After finished has none.
    pub fn start(&mut self, assist: Assist, pick: &AssistPick) {
        let target = match assist {
            Assist::After => None,
            Assist::Realtime => resolve(pick.mode, pick.pick.as_ref(), Some(&demo_orchestrator())),
        };
        self.live = (assist == Assist::Realtime)
            .then(|| Live::new(pick.mode == am_core::assist::AssistantMode::None));
        self.last = Some(DemoStart { assist, target });
    }

    /// The first state of a Realtime meeting (after `start`).
    pub fn begin(&self) -> Vec<MediaEvent> {
        self.live
            .iter()
            .map(|l| MediaEvent::Assist(AssistEv::State(l.view.clone())))
            .collect()
    }

    /// The meeting ended.
    pub fn stop(&mut self) {
        self.live = None;
    }

    /// One second of the recording passed.
    pub fn second(&mut self) -> Vec<MediaEvent> {
        self.live.as_mut().map_or_else(Vec::new, Live::second)
    }

    /// A panel command; `None` when it is not one.
    pub fn handle(&mut self, cmd: &crate::media::MediaCmd) -> Option<Vec<MediaEvent>> {
        use crate::media::MediaCmd as C;
        let l = self.live.as_mut()?;
        let mut out = Vec::new();
        match cmd {
            C::AssistMark { seq, state } => {
                if let Some(s) = l.suggestions.iter_mut().find(|s| s.seq == *seq) {
                    s.state = *state;
                    out.push(MediaEvent::Assist(AssistEv::Marked {
                        seq: *seq,
                        state: *state,
                    }));
                }
            }
            C::AssistClear => {
                for s in l
                    .suggestions
                    .iter_mut()
                    .filter(|s| s.state == MarkState::New)
                {
                    s.state = MarkState::Dismissed;
                    out.push(MediaEvent::Assist(AssistEv::Marked {
                        seq: s.seq,
                        state: MarkState::Dismissed,
                    }));
                }
            }
            C::AssistAsk(text) => {
                if l.live_only || l.stalled {
                    out.push(MediaEvent::Assist(AssistEv::Refused(
                        "the meeting assistant is not running".into(),
                    )));
                } else {
                    l.answer = Some((l.sec + 3, text.clone()));
                }
            }
            C::AssistPause(true) => {
                l.paused = true;
                out.push(MediaEvent::Assist(l.state(AssistState::Paused)));
            }
            C::AssistPause(false) => {
                l.paused = false;
                l.resume_at = Some(l.sec + 2);
                out.push(MediaEvent::Assist(l.state(AssistState::Reading)));
            }
            C::AssistRestart => {
                l.restart_at = Some(l.sec + 2);
                out.push(MediaEvent::Assist(l.state(AssistState::Starting)));
            }
            _ => return None,
        }
        Some(out)
    }
}

/// A usage-limit reading of `provider` with one 5 hour window at `pct` percent.
#[cfg(test)]
pub fn demo_limit(provider: crate::model::Provider, pct: u8) -> crate::model::ProviderLimit {
    use crate::model::{LimitStatus, LimitWindow, ProviderLimit};
    ProviderLimit {
        provider,
        status: LimitStatus::Ok,
        plan: None,
        source: Some("demo".into()),
        read_ago: Some(30),
        warn_pct: 80,
        pause_pct: 95,
        windows: vec![LimitWindow {
            group: None,
            window: "5h".into(),
            used_pct: pct,
            resets_in: "1 h 38 min".into(),
            resets_at: Some("12:50".into()),
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use am_core::assist::AssistantMode;

    #[test]
    fn a_realtime_start_names_the_orchestrator_by_default() {
        let mut d = DemoAssist::default();
        d.start(
            Assist::Realtime,
            &AssistPick {
                mode: AssistantMode::Floor,
                pick: None,
            },
        );
        assert_eq!(d.last.unwrap().target, Some(demo_orchestrator()));
    }

    #[test]
    fn live_transcript_only_and_after_finished_start_no_agent() {
        let mut d = DemoAssist::default();
        d.start(
            Assist::Realtime,
            &AssistPick {
                mode: AssistantMode::None,
                pick: None,
            },
        );
        assert_eq!(d.last.clone().unwrap().target, None);
        d.start(
            Assist::After,
            &AssistPick {
                mode: AssistantMode::Floor,
                pick: None,
            },
        );
        assert_eq!(d.last.unwrap().target, None);
    }
}
