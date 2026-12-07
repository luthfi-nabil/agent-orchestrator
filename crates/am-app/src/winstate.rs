//! Window size, position and maximised state across restarts (milestone 9, plan-m9.md 2.8, H6e).
//!
//! The UI owns `%APPDATA%\AgentMonitor\window.json` (the engine is the only writer of `app.json`,
//! so the UI does not add keys there). A saved position that is off every connected screen is
//! moved onto the main screen; the window is never smaller than [`MIN_W`] x [`MIN_H`].

use std::path::{Path, PathBuf};

pub const MIN_W: f32 = 1100.0;
pub const MIN_H: f32 = 700.0;
pub const DEFAULT_W: f32 = 1360.0;
pub const DEFAULT_H: f32 = 860.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WinState {
    pub w: f32,
    pub h: f32,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub maximized: bool,
}

impl Default for WinState {
    fn default() -> Self {
        Self {
            w: DEFAULT_W,
            h: DEFAULT_H,
            x: None,
            y: None,
            maximized: false,
        }
    }
}

impl WinState {
    fn from_json(v: &serde_json::Value) -> Self {
        let d = Self::default();
        let f = |k: &str| v.get(k).and_then(|x| x.as_f64()).map(|x| x as f32);
        Self {
            w: f("w").unwrap_or(d.w),
            h: f("h").unwrap_or(d.h),
            x: f("x"),
            y: f("y"),
            maximized: v
                .get("maximized")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
        }
    }

    fn to_json(self) -> serde_json::Value {
        serde_json::json!({ "w": self.w, "h": self.h, "x": self.x, "y": self.y, "maximized": self.maximized })
    }
}

/// `(left, top, width, height)` of the bounding box of every connected screen.
pub type Screen = (i32, i32, i32, i32);

impl WinState {
    /// Size at least the minimum and not bigger than the screens.
    pub fn clamped(mut self, screen: Option<Screen>) -> Self {
        if !self.w.is_finite() || !self.h.is_finite() {
            self.w = DEFAULT_W;
            self.h = DEFAULT_H;
        }
        self.w = self.w.max(MIN_W);
        self.h = self.h.max(MIN_H);
        if let Some((_, _, sw, sh)) = screen {
            self.w = self.w.min((sw as f32).max(MIN_W));
            self.h = self.h.min((sh as f32).max(MIN_H));
        }
        self
    }

    /// The saved position when at least 100 x 60 px of the window title strip lie on a screen;
    /// otherwise `None` (the OS then centres the window on the main screen).
    pub fn position_on(&self, screen: Option<Screen>) -> Option<(f32, f32)> {
        let (x, y) = (self.x?, self.y?);
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let Some((sx, sy, sw, sh)) = screen else {
            return Some((x, y));
        };
        let visible_w = (x + self.w).min((sx + sw) as f32) - x.max(sx as f32);
        let visible_h = (y + 60.0).min((sy + sh) as f32) - y.max(sy as f32);
        (visible_w >= 100.0 && visible_h >= 40.0).then_some((x, y))
    }
}

pub fn default_path() -> PathBuf {
    am_core::appstate::default_path().with_file_name("window.json")
}

pub fn load(path: &Path) -> WinState {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .map(|v| WinState::from_json(&v))
        .unwrap_or_default()
}

/// Temp file, then rename: a kill in between leaves the old file.
pub fn save(path: &Path, s: &WinState) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.am-tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(&s.to_json()).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, path)
}

/// Bounding box of all connected screens (Windows virtual screen); `None` elsewhere.
#[cfg(windows)]
pub fn virtual_screen() -> Option<Screen> {
    #[link(name = "user32")]
    extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
    }
    // SAFETY: GetSystemMetrics reads a system value and has no preconditions.
    let (x, y, w, h) = unsafe {
        (
            GetSystemMetrics(76),
            GetSystemMetrics(77),
            GetSystemMetrics(78),
            GetSystemMetrics(79),
        )
    };
    (w > 0 && h > 0).then_some((x, y, w, h))
}

#[cfg(not(windows))]
pub fn virtual_screen() -> Option<Screen> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Screen = (0, 0, 1920, 1080);

    #[test]
    fn a_missing_or_broken_file_gives_the_default() {
        let dir = std::env::temp_dir().join(format!("am-win-{}", std::process::id()));
        let p = dir.join("window.json");
        assert_eq!(load(&p), WinState::default());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&p, "{ not json").unwrap();
        assert_eq!(load(&p), WinState::default());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = std::env::temp_dir().join(format!("am-win-rt-{}", std::process::id()));
        let p = dir.join("window.json");
        let s = WinState {
            w: 1500.0,
            h: 900.0,
            x: Some(40.0),
            y: Some(30.0),
            maximized: true,
        };
        save(&p, &s).unwrap();
        assert_eq!(load(&p), s);
        assert!(!p.with_extension("json.am-tmp").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_position_off_every_screen_is_dropped() {
        let s = WinState {
            x: Some(5000.0),
            y: Some(200.0),
            ..Default::default()
        };
        assert_eq!(s.position_on(Some(SCREEN)), None);
        let s = WinState {
            x: Some(-4000.0),
            y: Some(100.0),
            ..Default::default()
        };
        assert_eq!(s.position_on(Some(SCREEN)), None);
        let ok = WinState {
            x: Some(100.0),
            y: Some(80.0),
            ..Default::default()
        };
        assert_eq!(ok.position_on(Some(SCREEN)), Some((100.0, 80.0)));
        // A second screen on the left makes a negative position valid.
        let two: Screen = (-1920, 0, 3840, 1080);
        let left = WinState {
            x: Some(-1500.0),
            y: Some(10.0),
            ..Default::default()
        };
        assert_eq!(left.position_on(Some(two)), Some((-1500.0, 10.0)));
        // Mostly off the right edge but the title strip is reachable.
        let edge = WinState {
            x: Some(1800.0),
            y: Some(10.0),
            w: 1360.0,
            ..Default::default()
        };
        assert_eq!(edge.position_on(Some(SCREEN)), Some((1800.0, 10.0)));
    }

    #[test]
    fn the_size_is_never_below_the_minimum_or_above_the_screen() {
        let small = WinState {
            w: 300.0,
            h: 200.0,
            ..Default::default()
        }
        .clamped(Some(SCREEN));
        assert_eq!((small.w, small.h), (MIN_W, MIN_H));
        let big = WinState {
            w: 9000.0,
            h: 9000.0,
            ..Default::default()
        }
        .clamped(Some(SCREEN));
        assert_eq!((big.w, big.h), (1920.0, 1080.0));
        let nan = WinState {
            w: f32::NAN,
            ..Default::default()
        }
        .clamped(None);
        assert_eq!(nan.w, DEFAULT_W);
    }
}
