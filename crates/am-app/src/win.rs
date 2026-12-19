//! The few Windows calls the suggestions window needs (milestone 11, M11-F05; spike
//! `docs/spike-overlay.md` sections 3 and 4). Everything is a no-op elsewhere, and a window handle
//! of `None` (tests, the demo) never reaches Windows.
//!
//! - [`set_exclude_from_capture`]: `SetWindowDisplayAffinity` with `WDA_EXCLUDEFROMCAPTURE`
//!   (Windows 10 version 2004 and later). Works on a see-through window (spike claim 13).
//! - [`ensure_no_activate`]: `WS_EX_NOACTIVATE`, so a click on the window never takes the focus.
//!   Winit rewrites the extended styles when the window is shown and when pass-through changes
//!   (spike 4.1), so the caller sets it after those steps and checks it on a timer.
//! - [`monitors`]: the screens, to find a saved place that is on none of them.

/// A screen or a window rectangle: left, top, width, height.
pub type Rect = (i32, i32, i32, i32);

#[cfg(windows)]
mod imp {
    use super::Rect;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowDisplayAffinity, GetWindowLongPtrW, SetWindowDisplayAffinity, SetWindowLongPtrW,
        GWL_EXSTYLE, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_NOACTIVATE,
    };

    fn h(hwnd: u64) -> HWND {
        hwnd as usize as HWND
    }

    pub fn set_exclude_from_capture(hwnd: u64, on: bool) -> bool {
        let mode = if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
        // SAFETY: a plain call with the handle Iced gave for a window of this process.
        unsafe { SetWindowDisplayAffinity(h(hwnd), mode) != 0 }
    }

    pub fn is_excluded_from_capture(hwnd: u64) -> Option<bool> {
        let mut mode = 0u32;
        // SAFETY: `mode` is a valid out pointer for the call.
        let ok = unsafe { GetWindowDisplayAffinity(h(hwnd), &mut mode) } != 0;
        ok.then_some(mode == WDA_EXCLUDEFROMCAPTURE)
    }

    pub fn ensure_no_activate(hwnd: u64) -> bool {
        // SAFETY: reads and writes the extended style bits of this process's own window.
        unsafe {
            let ex = GetWindowLongPtrW(h(hwnd), GWL_EXSTYLE);
            if ex & WS_EX_NOACTIVATE as isize != 0 {
                return false;
            }
            SetWindowLongPtrW(h(hwnd), GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
            true
        }
    }

    unsafe extern "system" fn collect(_: HMONITOR, _: HDC, r: *mut RECT, data: LPARAM) -> i32 {
        // SAFETY: `data` is the `Vec<Rect>` that `monitors` passed; `r` is valid during the call.
        let (v, r) = unsafe { (&mut *(data as *mut Vec<Rect>), &*r) };
        v.push((r.left, r.top, r.right - r.left, r.bottom - r.top));
        1
    }

    pub fn monitors() -> Vec<Rect> {
        let mut v: Vec<Rect> = Vec::new();
        // SAFETY: the callback only pushes to `v`, which outlives the call.
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(collect),
                &mut v as *mut Vec<Rect> as LPARAM,
            );
        }
        v
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Rect;
    pub fn set_exclude_from_capture(_: u64, _: bool) -> bool {
        false
    }
    pub fn is_excluded_from_capture(_: u64) -> Option<bool> {
        None
    }
    pub fn ensure_no_activate(_: u64) -> bool {
        false
    }
    pub fn monitors() -> Vec<Rect> {
        Vec::new()
    }
}

/// Tell Windows to leave the window out of every screen capture (`on`) or put it back. Returns
/// whether Windows accepted it.
pub fn set_exclude_from_capture(hwnd: u64, on: bool) -> bool {
    imp::set_exclude_from_capture(hwnd, on)
}

/// What Windows says now (read back); `None` when it cannot be read.
pub fn is_excluded_from_capture(hwnd: u64) -> Option<bool> {
    imp::is_excluded_from_capture(hwnd)
}

/// Set `WS_EX_NOACTIVATE` when the bit is missing; `true` when it had to be set.
pub fn ensure_no_activate(hwnd: u64) -> bool {
    imp::ensure_no_activate(hwnd)
}

/// Every connected screen (empty when Windows gives none or off Windows).
pub fn monitors() -> Vec<Rect> {
    imp::monitors()
}
