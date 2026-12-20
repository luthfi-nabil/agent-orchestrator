//! Recording and speech settings and the Meetings screen: what each message does (milestone 10,
//! M10-F01, M10-F02; criteria F18.2a to F18.2e, F18.4a, F18.4b, F18.9b). State is `App::media`;
//! the engine's answers arrive as `EngineEvent::Media`. The UI changes nothing itself: a setting is
//! shown at once, sent as one `MediaCmd::Set`, and replaced by what the engine sends back.

use iced::keyboard::{key::Named, Key, Modifiers};
use iced::Task;

use crate::app::*;
use crate::media::*;

/// Used by the key listener in `view.rs`: a key nothing else took, offered to the shortcut box.
pub(crate) fn raw_key(
    win: Option<iced::window::Id>,
    key: &Key,
    modifiers: Modifiers,
    free: bool,
) -> Option<Message> {
    free.then(|| {
        Message::Media(MediaMsg::RawKey {
            win,
            key: key.clone(),
            modifiers,
        })
    })
}

/// The key's name in a shortcut, or `None` for a modifier on its own.
pub fn key_name(key: &Key) -> Option<String> {
    match key {
        Key::Named(Named::Space) => Some("Space".into()),
        Key::Named(Named::Control | Named::Alt | Named::Shift | Named::Super | Named::AltGraph) => {
            None
        }
        Key::Named(n) => Some(format!("{n:?}")),
        Key::Character(c) => Some(c.to_uppercase()),
        Key::Unidentified => None,
    }
}

impl App {
    pub(crate) fn media_send(&mut self, cmd: MediaCmd) {
        if let Some(id) = self.active_floor_id() {
            self.media_send_to(id, cmd);
        } else {
            #[cfg(test)]
            self.media.ui.sent.push(cmd);
        }
    }

    pub(crate) fn media_send_to(&mut self, floor: FloorId, cmd: MediaCmd) {
        #[cfg(test)]
        self.media.ui.sent.push(cmd.clone());
        if floor != 0 {
            self.backend.media_cmd(floor, cmd);
        }
    }

    /// Meetings of the front folder (empty until the first event).
    pub fn meetings(&self) -> &[MeetingRow] {
        self.active_floor_id()
            .and_then(|f| self.media.meetings.get(&f))
            .map_or(&[], |v| v.as_slice())
    }

    /// Name of the front folder's tab, for "recording in tab …".
    pub fn media_folder_name(&self) -> String {
        self.tabs
            .get(self.active)
            .map(|t| t.name.clone())
            .unwrap_or_default()
    }

    /// Each tick: follow the engine's `media` feature and ask for the first view once.
    pub(crate) fn media_tick(&mut self) -> Task<Message> {
        self.media.data.available = self.backend.media_available();
        // Quit was asked while recording: leave as soon as the recording is saved.
        if self.media.ui.quit_after_stop && self.media.data.recording.is_none() {
            self.flush_all_moved_places();
            return iced::exit();
        }
        if !self.media.data.available || !self.tabs.get(self.active).is_some_and(|t| t.ready) {
            return Task::none();
        }
        self.assist_tick();
        if !self.media.requested {
            self.media.requested = true;
            self.media_send(MediaCmd::Read);
        }
        if let Some(f) = self.active_floor_id() {
            if self.media.listed.insert(f) {
                self.media_send(MediaCmd::MeetingList);
            }
        }
        Task::none()
    }

    /// Does the recording run in the tab at this index?
    pub(crate) fn records_in(&self, i: usize) -> bool {
        let (Some(r), Some(tab)) = (self.media.data.recording.as_ref(), self.tabs.get(i)) else {
            return false;
        };
        match (r.floor, tab.id) {
            (Some(f), Some(t)) => f == t,
            _ => r.tab == tab.name,
        }
    }

    pub(crate) fn apply_media(&mut self, e: MediaEvent) {
        let e = match e {
            MediaEvent::Detail(detail) => {
                self.apply_detail(*detail);
                return;
            }
            MediaEvent::Voice(v) => {
                self.apply_voice(v);
                return;
            }
            e => e,
        };
        let m = &mut self.media;
        match e {
            MediaEvent::Data(d) => {
                // The live meter and a standing refusal are not part of the storage snapshot.
                let (available, levels, refusal) =
                    (m.data.available, m.data.levels, m.data.refusal.take());
                m.data = *d;
                m.data.available = available;
                m.data.levels = levels;
                m.data.refusal = refusal;
                m.data.loaded = true;
            }
            MediaEvent::Models(v) => {
                m.data.model_dir_mb = v
                    .iter()
                    .map(|r| match r.state {
                        ModelState::Have => r.mb,
                        ModelState::Loading(p) | ModelState::Stopped(p) => r.mb * p as u32 / 100,
                        _ => 0,
                    })
                    .sum();
                m.data.models = v;
            }
            MediaEvent::Gpu(g) => m.data.gpu = g,
            MediaEvent::Sources(s) => m.data.sources = s,
            MediaEvent::Levels { you, others } => m.data.levels = (you, others),
            MediaEvent::Settings(s) => m.data.settings = *s,
            MediaEvent::Meetings { floor, rows } => {
                m.meetings.insert(floor, rows);
            }
            MediaEvent::Recording(r) => {
                if r.is_none() {
                    m.data.levels = (0, 0);
                }
                if let Some(r) = &r {
                    if m.assist.realtime {
                        m.assist.mute_changed(r.muted, r.seconds);
                    }
                }
                m.data.recording = r;
            }
            MediaEvent::Refused(why) => m.data.refusal = Some(why),
            MediaEvent::LiveLine { line, t1 } => self.apply_live_line(line, t1),
            MediaEvent::Assist(e) => self.apply_assist(e),
            MediaEvent::Detail(_) | MediaEvent::Voice(_) => {}
        }
    }

    /// Change settings: show it now, send it, and say so.
    pub(crate) fn media_edit(&mut self, f: impl FnOnce(&mut MediaSettings)) {
        let mut s = self.media.data.settings.clone();
        f(&mut s);
        if s == self.media.data.settings {
            return;
        }
        self.media.data.settings = s.clone();
        self.media.ui.say = Some("Saved.".into());
        self.media_send(MediaCmd::Set(Box::new(s)));
    }

    pub(crate) fn update_media(&mut self, m: MediaMsg) -> Task<Message> {
        match m {
            MediaMsg::ModelUse(n) => self.media_edit(|s| s.model = n),
            MediaMsg::ModelGet(n) => self.media_send(MediaCmd::ModelGet(n)),
            MediaMsg::ModelCancel(n) => self.media_send(MediaCmd::ModelCancel(n)),
            MediaMsg::ModelDelete(n) => self.media_send(MediaCmd::ModelDelete(n)),
            MediaMsg::UseFile => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Pick a Whisper model file (ggml-*.bin)")
                            .add_filter("Whisper model", &["bin"])
                            .pick_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    |p| Message::Media(MediaMsg::FilePicked(p)),
                );
            }
            MediaMsg::FilePicked(Some(p)) => self.media_send(MediaCmd::ModelUseFile(p)),
            MediaMsg::FilePicked(None) => {}
            MediaMsg::GpuSwitch(on) => self.media_edit(|s| s.gpu = on),
            MediaMsg::Language(l) => self.media_edit(|s| s.language = l),
            MediaMsg::HintsEdit(t) => self.media.ui.hints_draft = Some(t),
            MediaMsg::HintsSave => {
                if let Some(t) = self.media.ui.hints_draft.take() {
                    self.media_edit(|s| s.hints = t);
                }
            }
            MediaMsg::Resolution(r) => self.media_edit(|s| s.resolution = r),
            MediaMsg::Fps(f) => self.media_edit(|s| s.fps = f),
            MediaMsg::Quality(q) => self.media_edit(|s| s.quality = q),
            MediaMsg::Output(l) => self.media_edit(|s| s.output = device_from_label(&l)),
            MediaMsg::Mic(l) => self.media_edit(|s| s.mic = device_from_label(&l)),
            MediaMsg::TestToggle => {
                let on = !self.media.data.testing;
                self.media.data.testing = on;
                self.media.data.levels = (0, 0);
                self.media_send(MediaCmd::Test(on));
            }
            MediaMsg::NotesSwitch(on) => self.media_edit(|s| s.notes = on),
            MediaMsg::NotesAgent(l) => {
                self.media_edit(|s| s.notes_agent = (l != NOTES_DEFAULT).then_some(l))
            }
            MediaMsg::AssistPropose(a) => self.media_edit(|s| s.assist.propose = a),
            MediaMsg::AssistAssistant(l) => {
                let o = self.assistant_option(&l, false);
                if let Some(o) = o {
                    self.media_edit(|s| {
                        s.assist.assistant = o.mode;
                        if let Some((p, m)) = o.pick {
                            s.assist.provider = Some(p);
                            s.assist.model = (!m.is_empty()).then_some(m);
                        }
                    });
                }
            }
            MediaMsg::AssistBackup(l) => {
                if let Some(o) = self.assistant_option(&l, true) {
                    self.media_edit(|s| match o.pick {
                        Some((p, m)) => {
                            s.assist.backup_provider = Some(p);
                            s.assist.backup_model = (!m.is_empty()).then_some(m);
                        }
                        None => {
                            s.assist.backup_provider = None;
                            s.assist.backup_model = None;
                        }
                    });
                }
            }
            MediaMsg::AssistPace(p) => self.media_edit(|s| s.assist.pace = p),
            MediaMsg::AssistKind(k, on) => self.media_edit(|s| {
                s.assist.kinds.retain(|x| *x != k);
                if on {
                    s.assist.kinds.push(k);
                    s.assist.kinds.sort_by_key(|x| {
                        crate::assist::SuggestionKind::ALL
                            .iter()
                            .position(|y| y == x)
                    });
                }
            }),
            MediaMsg::AssistHideOverlay(on) => {
                self.media_edit(|s| s.assist.hide_overlay_from_capture = on)
            }
            MediaMsg::AssistHideApp(on) => self.media_edit(|s| s.assist.hide_app_from_capture = on),
            MediaMsg::AssistOpacity(d) => self.media_edit(|s| {
                s.assist.overlay_opacity =
                    (s.assist.overlay_opacity as i32 + d as i32 * 5).clamp(40, 100) as u32
            }),
            MediaMsg::AssistRows(d) => self.media_edit(|s| {
                s.assist.overlay_rows = (s.assist.overlay_rows as i32 + d as i32).clamp(1, 8) as u32
            }),
            MediaMsg::AssistLiveLine(on) => self.media_edit(|s| s.assist.overlay_live_line = on),
            MediaMsg::AssistAutoOpen(on) => self.media_edit(|s| s.assist.overlay_auto_open = on),
            MediaMsg::KeyListen => {
                self.media.ui.listening_key = true;
                self.media.ui.key_note = None;
            }
            MediaMsg::KeyReset => {
                self.media.ui.listening_key = false;
                self.media.ui.key_note =
                    Some(format!("Reset to {}.", DEFAULT_PTT.replace('+', " + ")));
                self.media_edit(|s| s.ptt = DEFAULT_PTT.into());
            }
            MediaMsg::RawKey {
                win,
                key,
                modifiers,
            } => {
                let is_main = win.is_none_or(|w| self.is_main_win(w));
                if is_main {
                    self.media_raw_key(&key, modifiers);
                }
                if !(is_main && self.media.ui.listening_key) {
                    return self.update_voice(crate::voice::VoiceMsg::KeyDown {
                        win,
                        key,
                        modifiers,
                    });
                }
            }
            MediaMsg::VoiceMax(d) => {
                self.media_edit(|s| s.voice_max_min = (s.voice_max_min as i8 + d).clamp(1, 5) as u8)
            }
            MediaMsg::MaxHours(d) => {
                self.media_edit(|s| s.max_hours = (s.max_hours as i8 + d).clamp(1, 12) as u8)
            }
            MediaMsg::OpenModelDir => {
                if let Ok(base) = std::env::var("LOCALAPPDATA") {
                    let dir = std::path::Path::new(&base)
                        .join("AgentMonitor")
                        .join("models");
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = open::that(dir);
                }
            }
            MediaMsg::QuitRequested => {
                if self.media.data.recording.is_some() {
                    self.modal = Some(Modal::QuitRecording);
                    self.term_focused = false;
                } else if !self.moved_windows.is_empty() {
                    self.modal = Some(Modal::QuitWithMoved);
                    self.term_focused = false;
                } else {
                    return iced::exit();
                }
            }
            MediaMsg::QuitStop => {
                self.modal = None;
                self.media.ui.quit_after_stop = true;
                self.flush_all_moved_places();
                self.stop_recording();
            }
            MediaMsg::CloseTabStop(key) => {
                self.modal = None;
                self.stop_recording();
                return self.close_tab(key);
            }
            MediaMsg::Mute => {
                let on = !self.media.data.recording.as_ref().is_some_and(|r| r.muted);
                if let Some(r) = &mut self.media.data.recording {
                    r.muted = on;
                    if self.media.assist.realtime {
                        self.media.assist.mute_changed(on, r.seconds);
                    }
                }
                self.rec_send(MediaCmd::MeetingMute(on));
            }
            MediaMsg::GoToRecording => return self.go_to_recording(),
            m @ (MediaMsg::AssistAskEdit(_)
            | MediaMsg::AssistAskSend
            | MediaMsg::AssistPin(_)
            | MediaMsg::AssistDismiss(_)
            | MediaMsg::AssistCopy(_)
            | MediaMsg::AssistClear
            | MediaMsg::AssistPause
            | MediaMsg::AssistResume
            | MediaMsg::AssistRestart
            | MediaMsg::AssistPickOther
            | MediaMsg::AssistCard(_)
            | MediaMsg::AssistDetach
            | MediaMsg::AssistOpenPanel
            | MediaMsg::AssistScrolled(_)
            | MediaMsg::AssistLatest) => return self.update_assist(m),
            m => self.update_media_dialog(m),
        }
        Task::none()
    }

    /// A key while the shortcut box listens (Esc cancels; a single key is refused).
    fn media_raw_key(&mut self, key: &Key, mods: Modifiers) {
        if !self.media.ui.listening_key {
            return;
        }
        if matches!(key, Key::Named(Named::Escape)) {
            self.media.ui.listening_key = false;
            return;
        }
        let Some(name) = key_name(key) else { return };
        match shortcut_text(mods.control(), mods.alt(), mods.shift(), &name) {
            Ok(text) => {
                self.media.ui.listening_key = false;
                self.media.ui.key_note = Some(format!(
                    "Shortcut set to {}. Works only while Agent Monitor is the window in front.",
                    text.replace('+', " + ")
                ));
                self.media_edit(|s| s.ptt = text);
            }
            Err(why) => self.media.ui.key_note = Some(why.to_owned()),
        }
    }

    /// The Meetings screen: the start dialog and the list.
    fn update_media_dialog(&mut self, m: MediaMsg) {
        match m {
            MediaMsg::StartOpen => {
                let now = chrono::Local::now();
                let d = &self.media.data;
                let form = StartForm::new(
                    &d.settings,
                    &d.sources,
                    now.format("%Y-%m-%d").to_string(),
                    now.format("%H:%M").to_string(),
                );
                self.media.data.refusal = None;
                let mut form = form;
                // Realtime that cannot be chosen is not proposed (F19.1d).
                if crate::assist::realtime_refusal(&self.media.data).is_some() {
                    form.assist = crate::assist::Assist::After;
                }
                self.media.ui.dialog = Some(form);
                self.media_send(MediaCmd::RefreshSources);
            }
            MediaMsg::StartClose => self.media.ui.dialog = None,
            MediaMsg::DTitle(t) => self.dialog_edit(|f| f.title = t),
            MediaMsg::DMode(mode) => self.dialog_edit(|f| f.mode = mode),
            MediaMsg::DSource(i) => self.dialog_edit(|f| f.source = Some(i)),
            MediaMsg::DNotes(on) => self.dialog_edit(|f| f.notes = on),
            MediaMsg::DAssist(a) => {
                let ok = a == crate::assist::Assist::After
                    || crate::assist::realtime_refusal(&self.media.data).is_none();
                if ok {
                    self.dialog_edit(|f| f.assist = a);
                }
            }
            MediaMsg::DAssistant(l) => {
                if let Some(o) = self.assistant_option(&l, false) {
                    self.dialog_edit(|f| {
                        f.assistant = o.mode;
                        if o.pick.is_some() {
                            f.pick = o.pick;
                        }
                    });
                }
            }
            MediaMsg::DRefresh => self.media_send(MediaCmd::RefreshSources),
            MediaMsg::DStart => self.start_recording(),
            MediaMsg::StopRecording => self.stop_recording(),
            MediaMsg::GoSettings => {
                self.media.ui.dialog = None;
                self.screen = Screen::Media;
            }
            m => self.update_meeting(m),
        }
    }

    /// The pick-list entry with this label (assistant list, or backup list with `backup`).
    pub(crate) fn assistant_option(
        &self,
        label: &str,
        backup: bool,
    ) -> Option<crate::assist::AssistOption> {
        let a = &self.media.data.settings.assist;
        let opts = if backup {
            crate::assist::backup_options(
                &self.providers,
                a.backup_provider
                    .as_deref()
                    .map(|p| (p, a.backup_model.as_deref().unwrap_or(""))),
            )
        } else {
            self.assistant_options()
        };
        opts.into_iter().find(|o| o.label == label)
    }

    /// The assistant list as the dialog and the settings show it.
    pub(crate) fn assistant_options(&self) -> Vec<crate::assist::AssistOption> {
        let a = &self.media.data.settings.assist;
        let orch = crate::assist::orchestrator_of(self.floor.as_ref());
        let saved = crate::assist::saved_pick(a);
        crate::assist::assistant_options(
            &self.providers,
            orch.as_ref(),
            saved.as_ref().map(|(p, m)| (p.as_str(), m.as_str())),
        )
    }

    /// Stop the running recording. The command goes to the floor that records, not the front one.
    fn stop_recording(&mut self) {
        self.rec_send(MediaCmd::MeetingStop);
    }

    fn rec_send(&mut self, cmd: MediaCmd) {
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

    /// The bar's "Go to the meeting": bring the recording tab to the front, on the Meetings screen.
    fn go_to_recording(&mut self) -> Task<Message> {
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
            self.screen = Screen::Meetings;
        }
        task
    }

    fn dialog_edit(&mut self, f: impl FnOnce(&mut StartForm)) {
        if let Some(form) = &mut self.media.ui.dialog {
            f(form);
        }
    }

    /// The Start button: only when the checks pass (the engine checks again and may refuse).
    fn start_recording(&mut self) {
        let Some(form) = self.media.ui.dialog.clone() else {
            return;
        };
        if !start_gate(&self.media.data, &form).can_start() {
            return;
        }
        let source = (form.mode == RecMode::Video)
            .then(|| {
                form.source
                    .and_then(|i| self.media.data.sources.source_name(i))
            })
            .flatten();
        // Realtime only when it can be chosen (F19.1d); the last choice is kept (F19.1a).
        let assist = if crate::assist::realtime_refusal(&self.media.data).is_some() {
            crate::assist::Assist::After
        } else {
            form.assist
        };
        let last = source.clone();
        self.media_edit(|s| {
            s.notice_seen = true;
            if last.is_some() {
                s.last_source = last;
            }
            s.assist.propose = assist;
        });
        // A new meeting: the panel of the last one goes (a Realtime start opens its page by itself).
        self.media.assist =
            crate::assist::AssistPanel::begin(assist == crate::assist::Assist::Realtime);
        self.media_send(MediaCmd::MeetingStart {
            title: form.title.trim().to_owned(),
            mode: form.mode,
            source,
            notes: form.notes,
            assist,
            assistant: crate::assist::AssistPick {
                mode: form.assistant,
                pick: form.pick.clone(),
            },
        });
        self.media.ui.dialog = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;

    /// An app on the demo backend with the first media events applied.
    fn app() -> App {
        let (mut app, _) = App::new(Box::new(FakeBackend::new()));
        app.media.data.available = true;
        app.media_send_floorless();
        app
    }

    impl App {
        /// Tests have no floor: seed the data the way the first `Read` answer would.
        fn media_send_floorless(&mut self) {
            let mut d = crate::fake_media::DemoMedia::seed("invoice-service");
            for e in d.handle(1, &MediaCmd::Read) {
                self.apply_media(e);
            }
        }
    }

    #[test]
    fn a_setting_is_shown_at_once_and_kept() {
        let mut a = app();
        let _ = a.update_media(MediaMsg::GpuSwitch(false));
        assert!(!a.media.data.settings.gpu);
        let _ = a.update_media(MediaMsg::Language(Language::English));
        assert_eq!(a.media.data.settings.language, Language::English);
        assert_eq!(a.media.ui.say.as_deref(), Some("Saved."));
    }

    #[test]
    fn device_pickers_store_none_for_the_windows_default() {
        let mut a = app();
        let _ = a.update_media(MediaMsg::Mic("Microphone Array (Realtek Audio)".into()));
        assert_eq!(
            a.media.data.settings.mic.as_deref(),
            Some("Microphone Array (Realtek Audio)")
        );
        let _ = a.update_media(MediaMsg::Mic("Windows default · Headset".into()));
        assert_eq!(a.media.data.settings.mic, None);
    }

    #[test]
    fn the_shortcut_box_takes_a_combination_and_refuses_a_single_key() {
        let mut a = app();
        let _ = a.update_media(MediaMsg::KeyListen);
        a.media_raw_key(&Key::Character("a".into()), Modifiers::empty());
        assert!(a.media.ui.listening_key, "a single key keeps listening");
        assert!(a
            .media
            .ui
            .key_note
            .as_deref()
            .unwrap()
            .contains("Ctrl, Alt or Shift"));
        a.media_raw_key(
            &Key::Character("k".into()),
            Modifiers::CTRL | Modifiers::SHIFT,
        );
        assert!(!a.media.ui.listening_key);
        assert_eq!(a.media.data.settings.ptt, "Ctrl+Shift+K");
        let _ = a.update_media(MediaMsg::KeyReset);
        assert_eq!(a.media.data.settings.ptt, DEFAULT_PTT);
    }

    #[test]
    fn keys_are_ignored_when_the_shortcut_box_is_not_listening() {
        let mut a = app();
        a.media_raw_key(&Key::Named(Named::Space), Modifiers::CTRL | Modifiers::ALT);
        assert_eq!(a.media.data.settings.ptt, DEFAULT_PTT);
    }

    #[test]
    fn steppers_stay_inside_their_range() {
        let mut a = app();
        for _ in 0..10 {
            let _ = a.update_media(MediaMsg::VoiceMax(1));
            let _ = a.update_media(MediaMsg::MaxHours(-1));
        }
        assert_eq!(a.media.data.settings.voice_max_min, 5);
        assert_eq!(a.media.data.settings.max_hours, 1);
    }

    #[test]
    fn hint_words_are_saved_only_on_enter() {
        let mut a = app();
        let _ = a.update_media(MediaMsg::HintsEdit("Midtrans, PPN".into()));
        assert_eq!(a.media.data.settings.hints, "");
        let _ = a.update_media(MediaMsg::HintsSave);
        assert_eq!(a.media.data.settings.hints, "Midtrans, PPN");
    }

    #[test]
    fn the_start_dialog_opens_with_the_last_source_and_a_ticked_notes_box() {
        let mut a = app();
        let _ = a.update_media(MediaMsg::StartOpen);
        let f = a.media.ui.dialog.as_ref().unwrap();
        assert_eq!(f.source, Some(0));
        assert!(f.notes);
        assert_eq!(f.mode, RecMode::Video);
    }

    #[test]
    fn a_refused_start_sends_nothing_and_keeps_the_dialog() {
        let mut a = app();
        a.media.data.free_mb = 100;
        let _ = a.update_media(MediaMsg::StartOpen);
        let _ = a.update_media(MediaMsg::DStart);
        assert!(a.media.ui.dialog.is_some());
        assert!(a.media.data.recording.is_none());
    }

    #[test]
    fn download_events_move_the_model_folder_size() {
        let mut a = app();
        let before = a.media.data.model_dir_mb;
        let mut models = a.media.data.models.clone();
        models[2].state = ModelState::Loading(50);
        a.apply_media(MediaEvent::Models(models));
        assert_eq!(a.media.data.model_dir_mb, before + 2950 / 2);
    }

    #[test]
    fn demo_download_runs_to_done_and_cancel_keeps_the_place() {
        let mut d = crate::fake_media::DemoMedia::seed("x");
        d.handle(1, &MediaCmd::ModelGet("small".into()));
        for _ in 0..60 {
            d.poll();
        }
        let p = match d.data.model("small").unwrap().state {
            ModelState::Loading(p) => p,
            ref s => panic!("{s:?}"),
        };
        assert!(p > 0 && p < 100);
        d.handle(1, &MediaCmd::ModelCancel("small".into()));
        assert_eq!(d.data.model("small").unwrap().state, ModelState::Stopped(p));
        d.handle(1, &MediaCmd::ModelGet("small".into()));
        assert_eq!(d.data.model("small").unwrap().state, ModelState::Loading(p));
        for _ in 0..400 {
            d.poll();
        }
        assert_eq!(d.data.model("small").unwrap().state, ModelState::Have);
    }

    #[test]
    fn demo_allows_one_recording_at_a_time() {
        let mut d = crate::fake_media::DemoMedia::seed("invoice-service");
        let start = MediaCmd::MeetingStart {
            title: "A".into(),
            mode: RecMode::Audio,
            source: None,
            notes: true,
            assist: Default::default(),
            assistant: Default::default(),
        };
        d.handle(1, &start);
        assert!(d.data.recording.is_some());
        let again = d.handle(1, &start);
        assert!(matches!(again[0], MediaEvent::Refused(_)));
        d.handle(1, &MediaCmd::MeetingStop);
        assert!(d.data.recording.is_none());
    }

    #[test]
    fn the_bar_exists_only_while_recording_and_names_the_hint() {
        let mut a = app();
        assert!(crate::screens::recbar::bar(&a).is_none());
        let mut r = RecInfo::new("invoice-service", "Weekly sync", 1267);
        r.hint = Some(RecHint::Disk { free_mb: 640 });
        a.apply_media(MediaEvent::Recording(Some(r)));
        assert!(crate::screens::recbar::bar(&a).is_some());
        a.apply_media(MediaEvent::Recording(None));
        assert!(crate::screens::recbar::bar(&a).is_none());
    }

    #[test]
    fn the_tab_mark_and_hint_words() {
        let r = RecInfo::new("t", "x", 1267);
        assert_eq!(r.tab_mark(), "● REC 21:07");
        assert_eq!(RecInfo::new("t", "x", 3725).tab_mark(), "● REC 1:02:05");
        assert!(RecHint::Disk { free_mb: 640 }.text().0, "disk is red");
        assert!(!RecHint::NoMic.text().0);
        assert!(RecHint::VideoStopped
            .text()
            .1
            .contains("sound still recording"));
    }

    #[test]
    fn mute_flips_at_once_and_the_window_close_asks_while_recording() {
        let mut a = app();
        a.apply_media(MediaEvent::Recording(Some(RecInfo::new("x", "A", 5))));
        let _ = a.update_media(MediaMsg::Mute);
        assert!(a.media.data.recording.as_ref().unwrap().muted);
        let _ = a.update_media(MediaMsg::QuitRequested);
        assert!(matches!(a.modal, Some(Modal::QuitRecording)));
        let _ = crate::screens::recbar::quit_dialog(&a);
        let _ = a.update_media(MediaMsg::QuitStop);
        assert!(a.media.ui.quit_after_stop);
        assert!(a.modal.is_none());
    }

    /// Every state of the two screens builds (no panic), as the mockup's states do.
    #[test]
    fn every_state_of_both_screens_and_the_dialog_draws() {
        let mut a = app();
        for scen in ["", "first", "mixed"] {
            for gpu in ["", "bad", "none"] {
                let mut d = crate::fake_media::DemoMedia::seed("x");
                d.scenario(scen, gpu);
                a.media.data = d.data.clone();
                a.media.data.available = true;
                let _ = crate::screens::media::view(&a);
            }
        }
        let _ = crate::screens::meetings::view(&a);
        for variant in 0..5 {
            let _ = a.update_media(MediaMsg::StartOpen);
            match variant {
                1 => a.media.data.free_mb = 2_150,
                2 => a.media.data.free_mb = 410,
                3 => a.media.data.sources.mics.clear(),
                4 => {
                    a.media.data.recording = Some(RecInfo::new("mobile-app", "Release check", 1267))
                }
                _ => {}
            }
            let _ = a.update_media(MediaMsg::DMode(if variant % 2 == 0 {
                RecMode::Video
            } else {
                RecMode::Audio
            }));
            assert!(crate::screens::meetings::start_dialog(&a).is_some());
            let _ = crate::screens::meetings::view(&a);
        }
        a.media.data.available = false;
        let _ = crate::screens::meetings::view(&a);
        let _ = crate::screens::media::view(&a);
    }
}
