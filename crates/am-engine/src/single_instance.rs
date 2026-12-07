//! One running app at a time (milestone 9, plan-m9.md 2.3, H3h).
//!
//! The first start takes a named mutex. A second start finds it, brings the first window to the
//! front and exits before it touches `app.json`, so that file has one writer. Off Windows there
//! is nothing to do and every start is the first.

/// Held for the life of the app; dropping it releases the mutex.
pub struct InstanceGuard {
    #[cfg(windows)]
    handle: isize,
}

/// The answer of [`acquire`].
pub enum Instance {
    /// This is the only running app; keep the guard until exit.
    First(InstanceGuard),
    /// Another app already runs.
    Already,
}

#[cfg(windows)]
mod imp {
    use super::{Instance, InstanceGuard};
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn acquire(name: &str) -> Instance {
        let n = wide(&format!("Local\\{name}"));
        // SAFETY: `n` is a NUL terminated UTF-16 string that outlives the call.
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, n.as_ptr());
            if h.is_null() {
                // The mutex cannot be made: do not block the start over it.
                return Instance::First(InstanceGuard { handle: 0 });
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(h);
                return Instance::Already;
            }
            Instance::First(InstanceGuard { handle: h as isize })
        }
    }

    impl Drop for InstanceGuard {
        fn drop(&mut self) {
            if self.handle != 0 {
                // SAFETY: the handle came from CreateMutexW and is closed once.
                unsafe {
                    CloseHandle(self.handle as _);
                }
            }
        }
    }

    struct Search {
        prefix: Vec<u16>,
        found: HWND,
    }

    unsafe extern "system" fn each(hwnd: HWND, lparam: isize) -> i32 {
        let s = &mut *(lparam as *mut Search);
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        let n = (n.max(0) as usize).min(buf.len());
        if n >= s.prefix.len() && buf[..n].windows(s.prefix.len()).any(|w| w == &s.prefix[..]) {
            s.found = hwnd;
            return 0;
        }
        1
    }

    pub fn focus_window(title_prefix: &str) -> bool {
        let mut s = Search {
            prefix: title_prefix.encode_utf16().collect(),
            found: std::ptr::null_mut(),
        };
        // SAFETY: `each` only reads `s` through the pointer while EnumWindows runs.
        unsafe {
            EnumWindows(Some(each), &mut s as *mut Search as isize);
            if s.found.is_null() {
                return false;
            }
            if IsIconic(s.found) != 0 {
                ShowWindow(s.found, SW_RESTORE);
            }
            SetForegroundWindow(s.found) != 0
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{Instance, InstanceGuard};
    pub fn acquire(_name: &str) -> Instance {
        Instance::First(InstanceGuard {})
    }
    pub fn focus_window(_title_prefix: &str) -> bool {
        false
    }
}

/// Take the app-wide mutex `name`.
pub fn acquire(name: &str) -> Instance {
    imp::acquire(name)
}

/// Bring the window whose title contains `title_prefix` to the front. Returns whether one
/// was found.
pub fn focus_window(title_prefix: &str) -> bool {
    imp::focus_window(title_prefix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_acquire_of_the_same_name_is_refused_until_the_first_is_dropped() {
        let name = format!("AgentMonitorTest{}", std::process::id());
        let first = acquire(&name);
        let Instance::First(guard) = first else {
            panic!("first acquire must win")
        };
        #[cfg(windows)]
        assert!(matches!(acquire(&name), Instance::Already));
        drop(guard);
        assert!(matches!(acquire(&name), Instance::First(_)));
    }
}
