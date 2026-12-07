//! Lists of screens and windows for the start dialog (plan-m10 2.5, F18.1a). Windows Graphics Capture.

use crate::{MediaError, Result};

/// One display. `index` is its place in the list the capture library gives (stable while the displays
/// are not changed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayInfo {
    pub index: usize,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub primary: bool,
}

/// One open application window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    /// The window handle as a number. Valid while the window exists.
    pub id: u64,
    pub title: String,
    /// Program file name, such as `chrome.exe`.
    pub process: String,
    pub width: i32,
    pub height: i32,
    /// A minimized window gives no picture (spike-media.md 2.5): the dialog says so.
    pub minimized: bool,
}

impl WindowInfo {
    /// "Title (program)" as the dialog shows it.
    pub fn label(&self) -> String {
        if self.process.is_empty() {
            self.title.clone()
        } else {
            format!("{} ({})", self.title, self.process)
        }
    }
}

/// What to record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureTarget {
    /// Index into [`list_displays`].
    Display(usize),
    /// [`WindowInfo::id`].
    Window(u64),
}

/// A window the list offers: a title, a real size, not the shell's desktop windows.
pub fn keep_window(title: &str, width: i32, height: i32) -> bool {
    let t = title.trim();
    !t.is_empty()
        && t != "Program Manager"
        && t != "Windows Input Experience"
        && width > 0
        && height > 0
}

/// Windows moves a minimized window to about (-32000, -32000).
pub fn is_minimized_rect(left: i32, top: i32) -> bool {
    left <= -30_000 || top <= -30_000
}

#[cfg(windows)]
pub fn list_displays() -> Result<Vec<DisplayInfo>> {
    use windows_capture::monitor::Monitor;
    let all = Monitor::enumerate().map_err(|e| MediaError::Device(e.to_string()))?;
    let primary = Monitor::primary().ok().and_then(|m| m.device_name().ok());
    let mut out = Vec::new();
    for (i, m) in all.iter().enumerate() {
        let device = m.device_name().ok();
        out.push(DisplayInfo {
            index: i,
            name: m.name().unwrap_or_else(|_| format!("Display {}", i + 1)),
            width: m.width().unwrap_or(0),
            height: m.height().unwrap_or(0),
            refresh_hz: m.refresh_rate().unwrap_or(0),
            primary: device.is_some() && device == primary,
        });
    }
    Ok(out)
}

#[cfg(windows)]
pub fn list_windows() -> Result<Vec<WindowInfo>> {
    use windows_capture::window::Window;
    let all = match Window::enumerate() {
        Ok(v) => v,
        // A process with no window-station access gets FALSE + ERROR_SUCCESS (0x00000000) from
        // EnumWindows: no windows are visible to it.
        Err(e) if e.to_string().contains("(0x00000000)") => Vec::new(),
        Err(e) => return Err(MediaError::Device(e.to_string())),
    };
    let mut out = Vec::new();
    for w in all {
        if !w.is_valid() {
            continue;
        }
        let title = w.title().unwrap_or_default();
        let (left, top, width, height) = match w.rect() {
            Ok(r) => (r.left, r.top, r.right - r.left, r.bottom - r.top),
            Err(_) => continue,
        };
        if !keep_window(&title, width, height) {
            continue;
        }
        out.push(WindowInfo {
            id: w.as_raw_hwnd() as usize as u64,
            title,
            process: w.process_name().unwrap_or_default(),
            width,
            height,
            minimized: is_minimized_rect(left, top),
        });
    }
    out.sort_by(|a, b| {
        a.minimized
            .cmp(&b.minimized)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    Ok(out)
}

#[cfg(not(windows))]
pub fn list_displays() -> Result<Vec<DisplayInfo>> {
    Err(MediaError::NotSupported)
}

#[cfg(not(windows))]
pub fn list_windows() -> Result<Vec<WindowInfo>> {
    Err(MediaError::NotSupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_filter_and_labels() {
        assert!(keep_window("Notes - Editor", 800, 600));
        assert!(!keep_window("", 800, 600));
        assert!(!keep_window("   ", 800, 600));
        assert!(!keep_window("Program Manager", 1920, 1080));
        assert!(!keep_window("Tiny", 0, 0));
        let w = WindowInfo {
            id: 1,
            title: "Meet".into(),
            process: "chrome.exe".into(),
            width: 1,
            height: 1,
            minimized: false,
        };
        assert_eq!(w.label(), "Meet (chrome.exe)");
        assert_eq!(
            WindowInfo {
                process: String::new(),
                ..w
            }
            .label(),
            "Meet"
        );
    }

    #[test]
    fn minimized_windows_are_found_by_their_parking_place() {
        assert!(is_minimized_rect(-32000, -32000));
        assert!(!is_minimized_rect(-1900, 10)); // a window on a monitor to the left
        assert!(!is_minimized_rect(0, 0));
    }

    /// F18.1a (the list part): the lists are produced on this PC. Needs a desktop; it only checks shape.
    #[cfg(windows)]
    #[test]
    fn lists_can_be_made_on_this_pc() {
        let d = list_displays().expect("displays");
        assert!(!d.is_empty());
        assert!(d.iter().all(|x| x.width > 0 && x.height > 0));
        assert!(d.iter().filter(|x| x.primary).count() <= 1);
        let w = list_windows().expect("windows");
        assert!(w.iter().all(|x| !x.title.trim().is_empty()));
    }
}
