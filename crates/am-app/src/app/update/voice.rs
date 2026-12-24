//! Voice input in the composers: what each message does (milestone 10, M10-F05; criteria F16.8a to
//! F16.8h). One recording at a time for the whole app. The shortcut comes from the app's key
//! listener (`MediaMsg::RawKey` for the press, `Message::Voice(KeyUp)` for the release) and works
//! only while the window has focus: no system-wide key is registered (F16.8d). The engine records
//! and transcribes; the UI shows the stage and puts the text in the box.

use std::sync::Arc;
use std::time::Instant;

use iced::widget::text_editor;
use iced::Task;

use crate::app::*;
use crate::composer::Chip;
use crate::media::MediaCmd;
use crate::model::{AttKind, AttachDraft};
use crate::voice::*;

impl App {
    /// Why the button cannot record now (F16.8g); `None` when it can.
    pub fn voice_off(&self) -> Option<Off> {
        let d = &self.media.data;
        if d.recording.is_some() {
            Some(Off::Meeting)
        } else if !d.model_ready() {
            Some(Off::NoModel)
        } else {
            None
        }
    }

    /// Is the button shown at all: the build has recording.
    pub fn voice_shown(&self) -> bool {
        self.media.data.available
    }

    /// Resolve which composer box a push-to-talk shortcut targets in `win` (M24b).
    fn voice_key_target_for_win(&self, win: Option<iced::window::Id>) -> Option<VoiceTarget> {
        match win {
            Some(w) if self.usage_win == Some(w) || self.overlay.win == Some(w) => None,
            Some(w) if self.popout.as_ref().is_some_and(|p| p.win == w) => {
                let p = self.popout.as_ref()?;
                let tab_key = self
                    .tab_key_of_floor(p.floor)
                    .unwrap_or_else(|| self.tab_key());
                Some(VoiceTarget {
                    win: Some(w),
                    tab_key,
                    floor: p.floor,
                    key: p.agent.clone(),
                })
            }
            Some(w) if self.moved_windows.contains_key(&w) => {
                let mw = self.moved_windows.get(&w)?;
                let key = mw.selected.clone()?;
                Some(VoiceTarget {
                    win: Some(w),
                    tab_key: mw.tab_key,
                    floor: mw.floor,
                    key,
                })
            }
            Some(w) if !self.is_main_win(w) => None,
            _ => {
                let key = if self.screen == Screen::Chat {
                    crate::composer::CHAT_KEY.to_string()
                } else {
                    self.selected.clone()?
                };
                Some(VoiceTarget {
                    win: win.or(self.main_win),
                    tab_key: self.tab_key(),
                    floor: self.active_floor_id().unwrap_or(0),
                    key,
                })
            }
        }
    }

    pub(crate) fn update_voice(&mut self, m: VoiceMsg) -> Task<Message> {
        if !self.voice_shown() {
            return Task::none();
        }
        match m {
            VoiceMsg::KeyDown {
                win,
                key,
                modifiers,
            } => {
                let ptt = self.media.data.settings.ptt.clone();
                if ptt_down(&ptt, &key, modifiers) {
                    if let Some(t) = self.voice_key_target_for_win(win) {
                        self.voice_start(t, Via::Shortcut);
                    }
                }
            }
            VoiceMsg::KeyUp {
                win,
                key,
                modifiers,
            } => {
                let ptt = self.media.data.settings.ptt.clone();
                let held_by_key = matches!(
                    &self.voice.stage,
                    Stage::Held {
                        via: Via::Shortcut,
                        target,
                        ..
                    } if target.win.is_none() || win.is_none() || target.win == win
                );
                if held_by_key && ptt_up(&ptt, &key, modifiers) {
                    self.voice_stop();
                }
            }
            VoiceMsg::MouseDown(target) => {
                let latched_here = matches!(
                    &self.voice.stage,
                    Stage::Held { latched: true, target: t, .. }
                        if t.tab_key == target.tab_key && t.key == target.key
                );
                if latched_here {
                    self.voice_stop();
                } else if self.voice_off() == Some(Off::NoModel) {
                    self.screen = Screen::Media;
                    if let Some(main) = self.main_win {
                        if target.win != Some(main) {
                            return iced::window::gain_focus(main);
                        }
                    }
                } else {
                    self.voice_start(target, Via::Mouse);
                }
            }
            VoiceMsg::MouseUp => {
                let mut stop = false;
                if let Stage::Held {
                    via: Via::Mouse,
                    latched,
                    since,
                    ..
                } = &mut self.voice.stage
                {
                    if !*latched {
                        if since.elapsed() < CLICK_MAX {
                            // A click: record until the next click.
                            *latched = true;
                        } else {
                            stop = true;
                        }
                    }
                }
                if stop {
                    self.voice_stop();
                }
            }
        }
        Task::none()
    }

    fn voice_start(&mut self, target: VoiceTarget, via: Via) {
        if !self.voice.stage.is_idle() || self.voice_off().is_some() {
            return;
        }
        self.voice
            .notes
            .remove(&(target.tab_key, target.key.clone()));
        let key = target.key.clone();
        let floor = target.floor;
        self.voice.stage = Stage::Held {
            target,
            via,
            latched: false,
            since: Instant::now(),
            secs: 0,
            level: 0,
        };
        self.media_send_to(floor, MediaCmd::VoiceStart { target: key });
    }

    /// Stop voice recording only if `win` owns the active recording (M24b).
    pub(crate) fn voice_stop_if_win(&mut self, win: Option<iced::window::Id>) {
        if self.voice.stage.matches_win(win, self.main_win) {
            self.voice_stop();
        }
    }

    /// Stop and transcribe; a hold shorter than 0.3 seconds does nothing (F16.8h).
    pub(crate) fn voice_stop(&mut self) {
        let Stage::Held {
            target,
            since,
            secs,
            ..
        } = self.voice.stage.clone()
        else {
            return;
        };
        if since.elapsed() < MIN_HOLD {
            self.media_send_to(target.floor, MediaCmd::VoiceCancel);
            self.voice.stage = Stage::Idle;
            return;
        }
        self.media_send_to(target.floor, MediaCmd::VoiceStop);
        self.voice.stage = Stage::Busy { target, secs };
    }

    /// Esc: keep no text and no file (F16.8f).
    pub(crate) fn voice_cancel(&mut self) {
        if let Stage::Held { target, .. } = &self.voice.stage {
            let floor = target.floor;
            self.media_send_to(floor, MediaCmd::VoiceCancel);
            self.voice.stage = Stage::Idle;
        }
    }

    pub(crate) fn apply_voice(&mut self, e: VoiceEvent) {
        match e {
            VoiceEvent::Recording { level, seconds } => {
                let max = self.media.data.settings.voice_max_min as u32 * 60;
                if let Stage::Held { secs, level: l, .. } = &mut self.voice.stage {
                    *secs = seconds;
                    *l = level;
                }
                // F16.8h: at the longest time it stops by itself and is transcribed.
                if seconds >= max {
                    self.voice_stop();
                }
            }
            VoiceEvent::Loading => {
                if let Some(t) = self.voice.stage.target().cloned() {
                    self.voice.stage = Stage::Loading { target: t };
                }
            }
            VoiceEvent::Text {
                target,
                text,
                audio,
                size,
                seconds,
                langs,
            } => {
                let vt = self
                    .voice
                    .stage
                    .target()
                    .cloned()
                    .unwrap_or_else(|| VoiceTarget {
                        win: self.main_win,
                        tab_key: self.tab_key(),
                        floor: self.active_floor_id().unwrap_or(0),
                        key: target,
                    });
                self.voice.stage = Stage::Idle;
                let d = self.draft_mut_in(vt.tab_key, &vt.key);
                let before = d.text.text();
                // At the cursor, where the user can correct it; nothing is sent.
                d.text
                    .perform(text_editor::Action::Edit(text_editor::Edit::Paste(
                        Arc::new(text),
                    )));
                let after = d.text.text();
                let origin = crate::composer::ComposerOrigin::Main {
                    tab_key: vt.tab_key,
                    floor: vt.floor,
                };
                self.composer_undo_external(origin, vt.floor, &vt.key, before, after);
                let d = self.draft_mut_in(vt.tab_key, &vt.key);
                d.chips.push(Chip {
                    att: AttachDraft {
                        kind: AttKind::Audio,
                        name: format!("voice {}", mmss(seconds)),
                        path: audio.display().to_string(),
                        size: Some(size),
                        pasted: true,
                    },
                    bad: None,
                });
                d.notice = None;
                d.validate();
                self.voice.notes.insert(
                    (vt.tab_key, vt.key),
                    Note::Added {
                        secs: seconds,
                        langs,
                    },
                );
            }
            VoiceEvent::Nothing { seconds } => {
                if let Some(vt) = self.voice.stage.target().cloned() {
                    self.voice
                        .notes
                        .insert((vt.tab_key, vt.key), Note::Nothing { secs: seconds });
                }
                self.voice.stage = Stage::Idle;
            }
            VoiceEvent::Failed { reason } => {
                if let Some(vt) = self.voice.stage.target().cloned() {
                    self.voice
                        .notes
                        .insert((vt.tab_key, vt.key), Note::Failed(reason));
                }
                self.voice.stage = Stage::Idle;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;
    use crate::media::{MediaCmd, ModelState, RecInfo};
    use iced::keyboard::{key::Named, Key, Modifiers};
    use std::time::Duration;

    const T: &str = "api-dev";

    fn app() -> App {
        let (mut app, _) = App::new(Box::new(FakeBackend::new()));
        app.media.data.available = true;
        let mut d = crate::fake_media::DemoMedia::seed("invoice-service");
        for e in d.handle(1, &MediaCmd::Read) {
            app.apply_media(e);
        }
        let name = app.media.data.settings.model.clone();
        for m in &mut app.media.data.models {
            if m.name == name {
                m.state = ModelState::Have;
            }
        }
        app
    }

    fn text(a: &mut App, t: &str) -> String {
        a.draft_mut(t).text.text()
    }

    fn event(secs: u32) -> VoiceEvent {
        VoiceEvent::Text {
            target: T.into(),
            text: "hello there".into(),
            audio: std::env::temp_dir().join("am-voice-test.wav"),
            size: 1000,
            seconds: secs,
            langs: "en".into(),
        }
    }

    fn age(a: &mut App, ms: u64) {
        if let Stage::Held { since, .. } = &mut a.voice.stage {
            *since = Instant::now() - Duration::from_millis(ms);
        }
    }

    fn target(a: &App) -> VoiceTarget {
        VoiceTarget {
            win: a.main_win,
            tab_key: a.tab_key(),
            floor: a.active_floor_id().unwrap_or(0),
            key: T.into(),
        }
    }

    #[test]
    fn shortcut_down_then_up_records_and_stops() {
        let mut a = app();
        a.selected = Some(T.into());
        let space = Key::Named(Named::Space);
        let mods = Modifiers::CTRL | Modifiers::ALT;
        let _ = a.update_voice(VoiceMsg::KeyDown {
            win: a.main_win,
            key: space.clone(),
            modifiers: mods,
        });
        assert!(matches!(
            a.voice.stage,
            Stage::Held {
                via: Via::Shortcut,
                ..
            }
        ));
        age(&mut a, 1000);
        let _ = a.update_voice(VoiceMsg::KeyUp {
            win: a.main_win,
            key: space,
            modifiers: mods,
        });
        assert!(matches!(a.voice.stage, Stage::Busy { .. }));
    }

    #[test]
    fn text_goes_into_the_box_with_an_audio_chip_and_is_not_sent() {
        let mut a = app();
        let vt = target(&a);
        a.voice.stage = Stage::Busy {
            target: vt.clone(),
            secs: 7,
        };
        a.apply_voice(event(7));
        assert!(a.voice.stage.is_idle());
        assert_eq!(text(&mut a, T).trim(), "hello there");
        let d = a.draft_mut(T);
        assert_eq!(d.chips.len(), 1);
        assert_eq!(d.chips[0].att.kind, AttKind::Audio);
        assert_eq!(d.chips[0].att.name, "voice 0:07");
        assert!(matches!(
            a.voice.notes.get(&(vt.tab_key, T.into())),
            Some(Note::Added { secs: 7, .. })
        ));
    }

    #[test]
    fn removing_the_chip_deletes_the_file_and_keeps_the_text() {
        let mut a = app();
        let p = std::env::temp_dir().join("am-voice-test.wav");
        std::fs::write(&p, b"RIFF").unwrap();
        a.voice.stage = Stage::Busy {
            target: target(&a),
            secs: 3,
        };
        a.apply_voice(event(3));
        a.draft_mut(T).remove(0);
        assert!(!p.exists());
        assert_eq!(text(&mut a, T).trim(), "hello there");
    }

    #[test]
    fn a_short_hold_does_nothing() {
        let mut a = app();
        a.voice_start(target(&a), Via::Shortcut);
        age(&mut a, 100);
        a.voice_stop();
        assert!(a.voice.stage.is_idle());
    }

    #[test]
    fn a_click_latches_and_the_next_click_stops() {
        let mut a = app();
        let vt = target(&a);
        let _ = a.update_voice(VoiceMsg::MouseDown(vt.clone()));
        let _ = a.update_voice(VoiceMsg::MouseUp);
        assert!(matches!(a.voice.stage, Stage::Held { latched: true, .. }));
        age(&mut a, 1000);
        let _ = a.update_voice(VoiceMsg::MouseDown(vt));
        assert!(matches!(a.voice.stage, Stage::Busy { .. }));
    }

    #[test]
    fn a_long_mouse_hold_stops_on_release() {
        let mut a = app();
        let _ = a.update_voice(VoiceMsg::MouseDown(target(&a)));
        age(&mut a, 1000);
        let _ = a.update_voice(VoiceMsg::MouseUp);
        assert!(matches!(a.voice.stage, Stage::Busy { .. }));
    }

    #[test]
    fn esc_keeps_no_text_and_loss_of_focus_transcribes() {
        let mut a = app();
        a.voice_start(target(&a), Via::Shortcut);
        a.voice_cancel();
        assert!(a.voice.stage.is_idle());
        a.voice_start(target(&a), Via::Shortcut);
        age(&mut a, 1000);
        let _ = a.update(Message::WindowFocus(false));
        assert!(matches!(a.voice.stage, Stage::Busy { .. }));
    }

    #[test]
    fn the_longest_time_stops_by_itself() {
        let mut a = app();
        a.voice_start(target(&a), Via::Mouse);
        age(&mut a, 1000);
        let max = a.media.data.settings.voice_max_min as u32 * 60;
        a.apply_voice(VoiceEvent::Recording {
            level: 3,
            seconds: max,
        });
        assert!(matches!(a.voice.stage, Stage::Busy { .. }));
    }

    #[test]
    fn silence_gives_a_note_and_no_text() {
        let mut a = app();
        let vt = target(&a);
        a.voice.stage = Stage::Busy {
            target: vt.clone(),
            secs: 3,
        };
        a.apply_voice(VoiceEvent::Nothing { seconds: 3 });
        assert!(a.voice.stage.is_idle());
        assert_eq!(text(&mut a, T), "");
        assert!(matches!(
            a.voice.notes.get(&(vt.tab_key, T.into())),
            Some(Note::Nothing { .. })
        ));
    }

    #[test]
    fn no_model_opens_the_settings_and_a_meeting_turns_the_button_off() {
        let mut a = app();
        for m in &mut a.media.data.models {
            m.state = ModelState::None;
        }
        assert_eq!(a.voice_off(), Some(Off::NoModel));
        let _ = a.update_voice(VoiceMsg::MouseDown(target(&a)));
        assert_eq!(a.screen, Screen::Media);
        assert!(a.voice.stage.is_idle());
        let mut b = app();
        b.media.data.recording = Some(RecInfo::new("invoice-service", "Sync", 10));
        assert_eq!(b.voice_off(), Some(Off::Meeting));
        let _ = b.update_voice(VoiceMsg::MouseDown(target(&b)));
        assert!(b.voice.stage.is_idle());
        let _ = MediaCmd::VoiceCancel;
    }
}
