//! The live panel of a Realtime meeting: what each message does (milestone 11, M11-F04; criteria
//! F19.3e, F19.3i, F19.4a, F19.8a). State is `MediaState::assist`; the engine's news arrives as
//! `MediaEvent::LiveLine` and `MediaEvent::Assist`. Pin, Dismiss and Clear all show at once and
//! are sent; the assistant only suggests, so nothing here touches a card or an agent.

use iced::Task;

use crate::app::*;
use crate::assist::{AssistEv, MarkState, LIVE_SCROLL};
use crate::media::*;

impl App {
    /// The meeting that records now: the row in `Recording` of the floor that records.
    pub(crate) fn recording_meeting(&self) -> Option<String> {
        let floor = self
            .media
            .data
            .recording
            .as_ref()
            .and_then(|r| r.floor)
            .or_else(|| self.active_floor_id())?;
        self.media
            .meetings
            .get(&floor)?
            .iter()
            .find(|m| m.state == MeetingState::Recording)
            .map(|m| m.id.clone())
    }

    /// Is the panel in front: the page of the recording meeting, in the recording's tab?
    pub fn assist_panel_visible(&self) -> bool {
        let Some(id) = self.recording_meeting() else {
            return false;
        };
        self.screen == Screen::Meetings
            && self.media.page.open.as_deref() == Some(id.as_str())
            && self.records_in(self.active)
    }

    /// The kinds the user chose to see.
    pub fn assist_kinds(&self) -> &[crate::assist::SuggestionKind] {
        &self.media.data.settings.assist.kinds
    }

    /// Suggestions that came since the user last looked (the chip).
    pub fn assist_unseen(&self) -> usize {
        self.media.assist.unseen(self.assist_kinds())
    }

    /// Each tick: what is on screen has been seen; open the page of a Realtime meeting once.
    pub(crate) fn assist_tick(&mut self) {
        if self.media.assist.open_when_listed && self.media.data.recording.is_some() {
            if let (true, Some(id)) = (
                matches!(self.screen, Screen::Meetings),
                self.recording_meeting(),
            ) {
                self.media.assist.open_when_listed = false;
                if self.media.page.open.is_none() {
                    self.media.page = MeetingUi {
                        open: Some(id.clone()),
                        ..Default::default()
                    };
                    self.media.detail = None;
                    self.media_send(MediaCmd::MeetingOpen(id));
                }
            }
        }
        if self.assist_panel_visible() {
            self.media.assist.mark_seen();
        }
    }

    pub(crate) fn apply_live_line(&mut self, line: SegLine, t1: u32) {
        if line
            .text
            .trim_start()
            .starts_with(crate::assist::SKIPPED_PREFIX)
        {
            self.media.assist.push_skipped(line.t, t1.max(line.t));
        } else {
            self.media.assist.push_segment(line);
        }
    }

    pub(crate) fn apply_assist(&mut self, e: AssistEv) {
        self.media.assist.apply(e);
    }

    pub(crate) fn update_assist(&mut self, m: MediaMsg) -> Task<Message> {
        match m {
            MediaMsg::AssistAskEdit(t) => self.media.assist.ask = t,
            MediaMsg::AssistAskSend => {
                let text = self.media.assist.ask.trim().to_owned();
                if !text.is_empty() && self.media.assist.assistant_on() {
                    self.media.assist.ask.clear();
                    self.media.assist.asked = Some(text.clone());
                    self.media.assist.refusal = None;
                    self.rec_send_assist(MediaCmd::AssistAsk(text));
                }
            }
            MediaMsg::AssistPin(seq) => {
                if let Some(state) = self.media.assist.toggle_pin(seq) {
                    self.rec_send_assist(MediaCmd::AssistMark { seq, state });
                }
            }
            MediaMsg::AssistDismiss(seq) => {
                if self.media.assist.dismiss(seq) {
                    self.rec_send_assist(MediaCmd::AssistMark {
                        seq,
                        state: MarkState::Dismissed,
                    });
                }
            }
            MediaMsg::AssistCopy(seq) => {
                let text = self
                    .media
                    .assist
                    .suggestions
                    .iter()
                    .find(|s| s.seq == seq)
                    .map(|s| s.text.clone());
                if let Some(text) = text {
                    self.media.assist.copied = Some(seq);
                    return iced::clipboard::write(text);
                }
            }
            MediaMsg::AssistClear => {
                self.media.assist.clear_all();
                self.rec_send_assist(MediaCmd::AssistClear);
            }
            MediaMsg::AssistPause => {
                self.media.assist.view.state = crate::assist::AssistState::Paused;
                self.media.assist.view.reason = None;
                self.rec_send_assist(MediaCmd::AssistPause(true));
            }
            MediaMsg::AssistResume => {
                self.media.assist.view.state = crate::assist::AssistState::Reading;
                self.rec_send_assist(MediaCmd::AssistPause(false));
            }
            MediaMsg::AssistRestart => {
                self.media.assist.view.state = crate::assist::AssistState::Starting;
                self.media.assist.view.reason = None;
                self.media.assist.refusal = None;
                self.rec_send_assist(MediaCmd::AssistRestart);
            }
            MediaMsg::AssistPickOther => self.screen = Screen::Providers,
            MediaMsg::AssistCard(key) => return self.update(Message::BoardSelectOpen(key)),
            MediaMsg::AssistDetach => self.media.assist.detach_asked = true,
            MediaMsg::AssistOpenPanel => {
                return self.go_to_recording_page();
            }
            MediaMsg::AssistScrolled(at_end) => self.media.assist.follow = at_end,
            MediaMsg::AssistLatest => {
                self.media.assist.follow = true;
                return iced::widget::operation::snap_to_end(iced::widget::Id::new(LIVE_SCROLL));
            }
            _ => {}
        }
        Task::none()
    }

    /// The commands of the panel go to the floor that records.
    fn rec_send_assist(&mut self, cmd: MediaCmd) {
        #[cfg(test)]
        self.media.ui.sent.push(cmd.clone());
        let floor = self
            .media
            .data
            .recording
            .as_ref()
            .and_then(|r| r.floor)
            .or_else(|| self.active_floor_id());
        if let Some(id) = floor {
            self.backend.media_cmd(id, cmd);
        }
    }

    /// The chip: bring the recording's tab to the front and open the meeting's page.
    pub(crate) fn go_to_recording_page(&mut self) -> Task<Message> {
        let mut task = Task::none();
        if let Some(i) = (0..self.tabs.len()).find(|&i| self.records_in(i)) {
            let key = self.tabs[i].key;
            if let Some(win) = self.moved_win_of_tab(key).map(|mw| mw.win) {
                task = self.rejoin_moved_window(win);
            } else {
                self.activate(i);
                if let Some(main) = self.main_win {
                    task = iced::window::gain_focus(main);
                }
            }
        }
        self.screen = Screen::Meetings;
        if let Some(id) = self.recording_meeting() {
            self.media.page = MeetingUi {
                open: Some(id.clone()),
                ..Default::default()
            };
            self.media.detail = None;
            self.media.assist.follow = true;
            self.media_send(MediaCmd::MeetingOpen(id));
        }
        self.media.assist.mark_seen();
        task
    }
}
