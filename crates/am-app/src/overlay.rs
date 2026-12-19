//! The suggestions window ("overlay") of a Realtime meeting (milestone 11, M11-F05; plan-m11.md
//! 2.11, mockup `design/overlay.html`, spike `docs/spike-overlay.md`; criteria F19.4b-F19.4h,
//! F19.7a, F19.7b).
//!
//! A second Iced daemon window: no title bar, see-through at the chosen level, always on top, not
//! in the taskbar, never taking the keyboard focus. This file holds its state and the update; the
//! drawing is `screens/overlay.rs`; the Windows calls are in `win.rs`.
//!
//! Build order from the spike (section 4): open it hidden, read its handle, set the capture switch,
//! show it, then set `WS_EX_NOACTIVATE`, and set that bit again whenever Iced may have rewritten the
//! styles (after the show, after Lock) and on every tick. Hiding from capture and see-through
//! combine on this PC, so no solid-background fallback is built.

use std::path::Path;

use am_core::appstate::AppState;
use am_core::assist::OverlayState;
use iced::window;
use iced::{Point, Size, Task};

use crate::app::{App, Message};
use crate::win::{self, Rect};

pub const MIN_W: u32 = 260;
pub const MIN_H: u32 = 140;
pub const MAX_W: u32 = 900;
pub const MAX_H: u32 = 900;
/// Distance of the reset place from the corner of the screen.
pub const MARGIN: i32 = 16;
/// "Meeting ended" stays 5 seconds (one tick is 66 ms).
pub const ENDED_TICKS: u32 = 76;
/// A moved or sized window is written to `app.json` this many ticks after the last change.
pub const SAVE_AFTER_TICKS: u32 = 8;

#[derive(Debug, Clone)]
pub enum OverlayMsg {
    /// The window's handle arrived (the open task ends with it).
    Handle(u64),
    /// Shown: set the no-focus style bit.
    Shown,
    /// A style change may have dropped the no-focus bit.
    Restyled,
    Moved(window::Id, Point),
    Resized(window::Id, Size),
    /// Pressed on the body: drag the window.
    Drag,
    /// Pressed on the corner grip: size the window.
    Grip,
    Lock,
    /// From the recording bar or the panel of the main window.
    Unlock,
    AttachBack,
    /// The see-through slider moved (shown at once, saved on release).
    Opacity(u32),
    OpacityDone,
}

/// State of the overlay: the window, its place, and the little timers around it.
#[derive(Debug, Default)]
pub struct OverlayWin {
    pub win: Option<window::Id>,
    /// Place, size and lock (saved in `app.json` under `overlay`).
    pub place: OverlayState,
    pub hwnd: Option<u64>,
    /// The window has been shown (after the hidden open).
    pub shown: bool,
    /// What the capture switch was last set to on the window.
    pub capture_applied: Option<bool>,
    /// Windows confirmed (read back) that the window is left out of captures; the mark shows it.
    pub capture_hidden: bool,
    /// A recording ran while the window was open.
    pub rec_seen: bool,
    /// The auto-open already fired for the recording that runs.
    pub auto_done: bool,
    /// Ticks since "Meeting ended" appeared.
    pub ended: Option<u32>,
    /// Ticks since the last move or size not yet written.
    pub dirty: Option<u32>,
    /// The slider's value while it is held.
    pub level_live: Option<u32>,
    /// Position of the main window, to find the screen it is on.
    pub main_pos: Option<Point>,
    /// Write `app.json` (false in tests and the demo).
    pub save: bool,
}

impl OverlayWin {
    pub fn is_locked(&self) -> bool {
        self.win.is_some() && self.place.locked
    }

    /// See-through level to draw, 0.4 to 1.0.
    pub fn level(&self, setting: u32) -> f32 {
        self.level_live.unwrap_or(setting).clamp(40, 100) as f32 / 100.0
    }
}

// ---- place ----------------------------------------------------------------------------------

fn overlap(a: Rect, b: Rect) -> (i32, i32) {
    let w = (a.0 + a.2).min(b.0 + b.2) - a.0.max(b.0);
    let h = (a.1 + a.3).min(b.1 + b.3) - a.1.max(b.1);
    (w, h)
}

/// The saved place made safe: size inside its limits; a place that is on no screen (a screen was
/// unplugged), or that was never saved, goes to the top right of the screen of the main window
/// (`main`, or the first screen). With no screen known the place is kept as it is.
pub fn fit_place(p: &OverlayState, screens: &[Rect], main: Option<Rect>) -> OverlayState {
    let mut o = p.clone();
    o.width = o.width.clamp(MIN_W, MAX_W);
    o.height = o.height.clamp(MIN_H, MAX_H);
    let never_saved = o.x == 0 && o.y == 0;
    if screens.is_empty() {
        return o;
    }
    let me: Rect = (o.x, o.y, o.width as i32, o.height as i32);
    let seen = !never_saved
        && screens.iter().any(|s| {
            let (w, h) = overlap(me, *s);
            w >= 80 && h >= 40
        });
    if seen {
        return o;
    }
    let target = main
        .and_then(|m| {
            let c = (m.0 + m.2 / 2, m.1 + m.3 / 2);
            screens
                .iter()
                .find(|s| c.0 >= s.0 && c.0 < s.0 + s.2 && c.1 >= s.1 && c.1 < s.1 + s.3)
        })
        .or_else(|| screens.first())
        .copied()
        .unwrap_or((0, 0, 1920, 1080));
    o.x = target.0 + target.2 - o.width as i32 - MARGIN;
    o.y = target.1 + MARGIN;
    o
}

/// The saved place (defaults when the file or the key is missing or broken).
pub fn load_place(path: &Path) -> OverlayState {
    AppState::load(path)
        .map(|s| OverlayState::from_extra(&s.extra))
        .unwrap_or_default()
}

/// Write the place into `app.json` under `overlay`; every other key stays.
pub fn save_place(path: &Path, o: &OverlayState) -> Result<(), String> {
    // S8: the engine thread saves the tabs into the same file; one lock for both sequences.
    let _app_json = am_core::appstate::lock_app_json();
    let mut s = AppState::load(path).map_err(|e| e.to_string())?;
    o.put_into(&mut s.extra);
    s.save(path).map_err(|e| e.to_string())
}

// ---- the app's side -------------------------------------------------------------------------

fn msg(m: OverlayMsg) -> Message {
    Message::Overlay(m)
}

impl App {
    /// The main window's rectangle, when its place is known.
    fn main_rect(&self) -> Option<Rect> {
        let p = self.overlay.main_pos?;
        Some((
            p.x as i32,
            p.y as i32,
            self.win_size.width as i32,
            self.win_size.height as i32,
        ))
    }

    fn overlay_write(&self) {
        if self.overlay.save && !cfg!(test) {
            if let Err(e) = save_place(&am_core::appstate::default_path(), &self.overlay.place) {
                eprintln!("cannot save the suggestions window place: {e}");
            }
        }
    }

    /// Load the saved place at start.
    pub(crate) fn overlay_init(&mut self, save: bool) {
        self.overlay.save = save;
        if save && !cfg!(test) {
            self.overlay.place = load_place(&am_core::appstate::default_path());
            self.overlay.place.detached = false;
        }
    }

    /// Open the window (hidden first, see the file header); nothing when it is open.
    pub(crate) fn overlay_open(&mut self) -> Task<Message> {
        if self.overlay.win.is_some() {
            return Task::none();
        }
        let fit = fit_place(&self.overlay.place, &win::monitors(), self.main_rect());
        self.overlay.place = OverlayState {
            detached: true,
            locked: fit.locked,
            ..fit
        };
        let p = &self.overlay.place;
        let (id, open) = window::open(window::Settings {
            size: Size::new(p.width as f32, p.height as f32),
            position: window::Position::Specific(Point::new(p.x as f32, p.y as f32)),
            min_size: Some(Size::new(MIN_W as f32, MIN_H as f32)),
            visible: false,
            resizable: true,
            decorations: false,
            transparent: true,
            level: window::Level::AlwaysOnTop,
            exit_on_close_request: false,
            platform_specific: window::settings::PlatformSpecific {
                skip_taskbar: true,
                ..Default::default()
            },
            ..Default::default()
        });
        self.overlay.win = Some(id);
        self.overlay.hwnd = None;
        self.overlay.shown = false;
        self.overlay.capture_applied = None;
        self.overlay.ended = None;
        self.overlay.dirty = None;
        self.overlay.level_live = None;
        self.overlay.rec_seen = self.media.data.recording.is_some();
        self.overlay_write();
        open.then(window::raw_id::<Message>)
            .map(|h| msg(OverlayMsg::Handle(h)))
    }

    /// Close the window and keep its place.
    pub(crate) fn overlay_close(&mut self) -> Task<Message> {
        let Some(id) = self.overlay.win.take() else {
            return Task::none();
        };
        self.overlay.hwnd = None;
        self.overlay.shown = false;
        self.overlay.ended = None;
        self.overlay.dirty = None;
        self.overlay.level_live = None;
        self.overlay.place.detached = false;
        self.overlay_write();
        window::close(id)
    }

    /// Set the capture switch on the window when it differs from what is set.
    fn overlay_apply_capture(&mut self) {
        let want = self.media.data.settings.assist.hide_overlay_from_capture;
        self.overlay.capture_hidden = match self.overlay.hwnd {
            Some(h) => {
                win::set_exclude_from_capture(h, want);
                // Read it back: the mark must show what is true, not what was asked.
                win::is_excluded_from_capture(h) == Some(true)
            }
            None => want,
        };
        self.overlay.capture_applied = Some(want);
    }

    /// The window moved or was sized by the user.
    fn overlay_changed(&mut self) {
        self.overlay.dirty = Some(0);
    }

    pub(crate) fn update_overlay(&mut self, m: OverlayMsg) -> Task<Message> {
        let Some(id) = self.overlay.win else {
            // A late answer of a window that is closed already.
            if let OverlayMsg::Moved(w, p) = m {
                if self.main_win == Some(w) {
                    self.overlay.main_pos = Some(p);
                }
            }
            return Task::none();
        };
        match m {
            OverlayMsg::Handle(h) => {
                self.overlay.hwnd = Some(h);
                self.overlay_apply_capture();
                return window::set_mode(id, window::Mode::Windowed)
                    .chain(Task::done(msg(OverlayMsg::Shown)));
            }
            OverlayMsg::Shown => {
                self.overlay.shown = true;
                if let Some(h) = self.overlay.hwnd {
                    win::ensure_no_activate(h);
                }
                if self.overlay.place.locked {
                    return window::enable_mouse_passthrough(id)
                        .chain(Task::done(msg(OverlayMsg::Restyled)));
                }
            }
            OverlayMsg::Restyled => {
                if let Some(h) = self.overlay.hwnd {
                    win::ensure_no_activate(h);
                }
            }
            OverlayMsg::Moved(w, p) => {
                if w == id {
                    // Windows reports (-32000, -32000) for a minimised window.
                    if self.overlay.shown && p.x > -20000.0 && p.y > -20000.0 {
                        self.overlay.place.x = p.x.round() as i32;
                        self.overlay.place.y = p.y.round() as i32;
                        self.overlay_changed();
                    }
                } else if self.main_win == Some(w) {
                    self.overlay.main_pos = Some(p);
                }
            }
            OverlayMsg::Resized(w, s) => {
                if w == id && self.overlay.shown && s.width >= 1.0 && s.height >= 1.0 {
                    self.overlay.place.width = (s.width.round() as u32).clamp(MIN_W, MAX_W);
                    self.overlay.place.height = (s.height.round() as u32).clamp(MIN_H, MAX_H);
                    self.overlay_changed();
                }
            }
            OverlayMsg::Drag => {
                if !self.overlay.place.locked {
                    return window::drag(id);
                }
            }
            OverlayMsg::Grip => {
                if !self.overlay.place.locked {
                    return window::drag_resize(id, window::Direction::SouthEast);
                }
            }
            OverlayMsg::Lock => return self.overlay_set_lock(true),
            OverlayMsg::Unlock => return self.overlay_set_lock(false),
            OverlayMsg::AttachBack => return self.overlay_close(),
            OverlayMsg::Opacity(v) => self.overlay.level_live = Some(v.clamp(40, 100)),
            OverlayMsg::OpacityDone => {
                if let Some(v) = self.overlay.level_live.take() {
                    self.media_edit(|s| s.assist.overlay_opacity = v);
                }
            }
        }
        Task::none()
    }

    fn overlay_set_lock(&mut self, on: bool) -> Task<Message> {
        let Some(id) = self.overlay.win else {
            return Task::none();
        };
        if self.overlay.place.locked == on {
            return Task::none();
        }
        self.overlay.place.locked = on;
        self.overlay_write();
        let pass = if on {
            window::enable_mouse_passthrough(id)
        } else {
            window::disable_mouse_passthrough(id)
        };
        // Iced rewrites the styles when pass-through changes (spike 4.1).
        pass.chain(Task::done(msg(OverlayMsg::Restyled)))
    }

    /// After every update: open on "Detach" or by itself, show "Meeting ended", close, keep the
    /// switches and the place true.
    pub(crate) fn overlay_sync(&mut self, ticked: bool) -> Vec<Task<Message>> {
        let mut tasks = Vec::new();
        let recording = self.media.data.recording.is_some();
        let realtime = self.media.assist.realtime;

        if std::mem::take(&mut self.media.assist.detach_asked) && realtime && recording {
            tasks.push(self.overlay_open());
        }
        let auto = self.media.data.settings.assist.overlay_auto_open;
        if auto && recording && realtime && !self.overlay.auto_done {
            self.overlay.auto_done = true;
            tasks.push(self.overlay_open());
        }
        if !recording {
            self.overlay.auto_done = false;
        }

        if self.overlay.win.is_some() {
            if recording {
                self.overlay.rec_seen = true;
                self.overlay.ended = None;
            } else if self.overlay.rec_seen && self.overlay.ended.is_none() {
                self.overlay.ended = Some(0);
            }
            if ticked {
                if let Some(n) = &mut self.overlay.ended {
                    *n += 1;
                    if *n >= ENDED_TICKS {
                        tasks.push(self.overlay_close());
                    }
                }
            }
        }
        if self.overlay.win.is_some() && ticked {
            let want = self.media.data.settings.assist.hide_overlay_from_capture;
            if self.overlay.capture_applied != Some(want) {
                self.overlay_apply_capture();
            }
            if self.overlay.shown {
                if let Some(h) = self.overlay.hwnd {
                    win::ensure_no_activate(h);
                }
            }
            if let Some(n) = &mut self.overlay.dirty {
                *n += 1;
                if *n >= SAVE_AFTER_TICKS {
                    self.overlay.dirty = None;
                    self.overlay_write();
                }
            }
        }
        tasks
    }
}

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod tests;
