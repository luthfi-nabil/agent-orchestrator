//! "Hide the whole Agent Monitor window from screen sharing" (milestone 11 fix pass, M11R-3).
//!
//! While a Realtime recording runs and `assist.hide_app_from_capture` is on, the main window (and
//! the terminal pop-out, which can show the assistant agent's screen with the meeting text) is set
//! to `WDA_EXCLUDEFROMCAPTURE`. It is put back when the recording ends or the switch is turned
//! off. The result is read back from Windows, as the suggestions window does, so the screen never
//! says "hidden" when Windows refused. The usage window shows limits only, no meeting content, so
//! it is not touched. The suggestions window has its own switch (`overlay.rs`).

use std::collections::HashMap;

use iced::Task;

use crate::app::{App, Message};
use crate::win;

/// Which window a handle belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppWin {
    Main,
    Pop,
    Moved(iced::window::Id),
}

/// One window of the app: its handle and what was last set on it.
#[derive(Debug, Default, Clone, Copy)]
pub struct CaptureWin {
    pub hwnd: Option<u64>,
    /// What was last set (the handle it was set on is kept to notice a new window).
    pub applied: Option<(Option<u64>, bool)>,
    /// Windows confirmed (read back) the window is left out of captures.
    pub hidden: bool,
}

#[derive(Debug, Default)]
pub struct AppCapture {
    pub main: CaptureWin,
    pub pop: CaptureWin,
    pub moved: HashMap<iced::window::Id, CaptureWin>,
}

impl AppCapture {
    fn win_mut(&mut self, w: AppWin) -> &mut CaptureWin {
        match w {
            AppWin::Main => &mut self.main,
            AppWin::Pop => &mut self.pop,
            AppWin::Moved(id) => self.moved.entry(id).or_default(),
        }
    }

    /// Some window the switch is on for could not be left out of captures.
    pub fn refused(&self) -> bool {
        [&self.main, &self.pop]
            .into_iter()
            .chain(self.moved.values())
            .any(|w| matches!(w.applied, Some((_, true))) && !w.hidden)
    }
}

impl CaptureWin {
    /// Set the switch to `want` unless it is set already on this very handle.
    fn apply(&mut self, want: bool) {
        if self.applied == Some((self.hwnd, want)) {
            return;
        }
        self.hidden = match self.hwnd {
            Some(h) => {
                win::set_exclude_from_capture(h, want);
                // Read it back: the mark must show what is true, not what was asked.
                win::is_excluded_from_capture(h) == Some(true)
            }
            // No window handle (tests, the demo): nothing to ask Windows.
            None => want,
        };
        self.applied = Some((self.hwnd, want));
    }
}

impl App {
    /// The setting is on and a Realtime meeting records.
    pub fn app_capture_wanted(&self) -> bool {
        self.media.data.recording.is_some()
            && self.media.assist.realtime
            && self.media.data.settings.assist.hide_app_from_capture
    }

    /// Windows refused to hide the app; shown beside the switch and on the recording bar.
    pub fn app_capture_refused(&self) -> bool {
        self.app_capture.refused()
    }

    /// Ask for the handle of a window of this app.
    pub(crate) fn app_handle_task(&self, which: AppWin) -> Task<Message> {
        let id = match which {
            AppWin::Main => self.main_win,
            AppWin::Pop => self.popout.as_ref().map(|p| p.win),
            AppWin::Moved(id) => self.moved_windows.contains_key(&id).then_some(id),
        };
        match id {
            Some(id) => {
                iced::window::raw_id::<Message>(id).map(move |h| Message::AppHandle(which, h))
            }
            None => Task::none(),
        }
    }

    pub(crate) fn app_handle(&mut self, which: AppWin, hwnd: u64) -> Task<Message> {
        if let AppWin::Moved(id) = which {
            if !self.moved_windows.contains_key(&id) {
                return Task::none();
            }
        }
        self.app_capture.win_mut(which).hwnd = Some(hwnd);
        let want = self.app_capture_wanted();
        match which {
            AppWin::Main => Task::none(),
            AppWin::Pop => {
                // S12: a terminal window opened hidden is shown now: the switch is applied first and read
                // back. If Windows refuses, the window is still shown (never left invisible); the refusal
                // is reported by `app_capture_refused`.
                let Some(p) = self.popout.as_mut() else {
                    return Task::none();
                };
                self.app_capture.pop.apply(want);
                if p.shown {
                    return Task::none();
                }
                p.shown = true;
                iced::window::set_mode(p.win, iced::window::Mode::Windowed)
            }
            AppWin::Moved(id) => {
                let Some(mw) = self.moved_windows.get_mut(&id) else {
                    return Task::none();
                };
                self.app_capture.moved.entry(id).or_default().apply(want);
                if mw.shown {
                    return Task::none();
                }
                mw.shown = true;
                let show = iced::window::set_mode(id, iced::window::Mode::Windowed);
                if mw.place.maximized {
                    Task::batch([show, iced::window::maximize(id, true)])
                } else {
                    show
                }
            }
        }
    }

    /// The terminal window closed: forget its handle.
    pub(crate) fn app_capture_pop_closed(&mut self) {
        self.app_capture.pop = CaptureWin::default();
    }

    /// A moved floor window closed: forget its handle.
    pub(crate) fn app_capture_moved_closed(&mut self, id: iced::window::Id) {
        self.app_capture.moved.remove(&id);
    }

    /// After every update: keep the switch on the windows true to the setting and the recording.
    pub(crate) fn app_capture_sync(&mut self) {
        let want = self.app_capture_wanted();
        self.app_capture.main.apply(want);
        if self.popout.is_some() {
            self.app_capture.pop.apply(want);
        }
        let open_ids: Vec<iced::window::Id> = self.moved_windows.keys().copied().collect();
        self.app_capture
            .moved
            .retain(|k, _| self.moved_windows.contains_key(k));
        for id in open_ids {
            self.app_capture.moved.entry(id).or_default().apply(want);
        }
    }
}

#[cfg(test)]
#[path = "appcapture_tests.rs"]
mod tests;
