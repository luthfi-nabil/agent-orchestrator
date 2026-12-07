//! Raw Windows helpers for the spike (the "one Windows call" module of the plan, plus test tools).
use std::process::{Command, Stdio};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn h(x: isize) -> HWND { x as HWND }

pub fn set_affinity(hwnd: isize, hide: bool) -> bool {
    unsafe { SetWindowDisplayAffinity(h(hwnd), if hide { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) != 0 }
}
pub fn get_affinity(hwnd: isize) -> u32 {
    let mut a = 0u32;
    unsafe { GetWindowDisplayAffinity(h(hwnd), &mut a) };
    a
}
pub fn last_error() -> u32 { unsafe { GetLastError() } }

pub fn set_noactivate(hwnd: isize) {
    unsafe {
        let ex = GetWindowLongPtrW(h(hwnd), GWL_EXSTYLE);
        SetWindowLongPtrW(h(hwnd), GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
    }
}
pub fn exstyle(hwnd: isize) -> isize { unsafe { GetWindowLongPtrW(h(hwnd), GWL_EXSTYLE) } }
pub fn visible(hwnd: isize) -> bool { unsafe { IsWindowVisible(h(hwnd)) != 0 } }
pub fn foreground() -> isize { unsafe { GetForegroundWindow() as isize } }
pub fn focus(hwnd: isize) {
    unsafe {
        // Alt key tap allows SetForegroundWindow from a background process.
        keybd_event(VK_MENU as u8, 0, 0, 0);
        SetForegroundWindow(h(hwnd));
        keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}
pub fn rect(hwnd: isize) -> (i32, i32, i32, i32) {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe { GetWindowRect(h(hwnd), &mut r) };
    (r.left, r.top, r.right, r.bottom)
}
pub fn dpi(hwnd: isize) -> f32 { unsafe { GetDpiForWindow(h(hwnd)) as f32 / 96.0 } }
pub fn monitors() -> i32 { unsafe { GetSystemMetrics(SM_CMONITORS) } }
pub fn build() -> String {
    let o = Command::new("cmd").args(["/c", "ver"]).output().ok();
    o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}
pub fn window_from_point(x: i32, y: i32) -> isize { unsafe { WindowFromPoint(POINT { x, y }) as isize } }

/// Colour of one screen pixel as read through GDI (what GDI screen-capture tools see).
pub fn pixel(x: i32, y: i32) -> (u8, u8, u8) {
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        let c = GetPixel(dc, x, y);
        ReleaseDC(std::ptr::null_mut(), dc);
        ((c & 0xff) as u8, ((c >> 8) & 0xff) as u8, ((c >> 16) & 0xff) as u8)
    }
}

pub fn cpu_seconds() -> f64 {
    unsafe {
        let (mut c, mut e, mut k, mut u) = (std::mem::zeroed::<FILETIME>(), std::mem::zeroed::<FILETIME>(), std::mem::zeroed::<FILETIME>(), std::mem::zeroed::<FILETIME>());
        GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
        let t = |f: FILETIME| (((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64) as f64 / 1e7;
        t(k) + t(u)
    }
}

pub fn move_cursor(x: i32, y: i32) { unsafe { SetCursorPos(x, y); } }
fn mouse(flags: u32) {
    unsafe {
        let mut i: INPUT = std::mem::zeroed();
        i.r#type = INPUT_MOUSE;
        i.Anonymous.mi = MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 };
        SendInput(1, &i, std::mem::size_of::<INPUT>() as i32);
    }
}
pub fn click(x: i32, y: i32) {
    move_cursor(x, y);
    std::thread::sleep(std::time::Duration::from_millis(100));
    mouse(MOUSEEVENTF_LEFTDOWN);
    std::thread::sleep(std::time::Duration::from_millis(80));
    mouse(MOUSEEVENTF_LEFTUP);
}
/// Press at (x,y), move by (dx,dy) in steps, release. Blocks ~1 s; the modal drag loop of the
/// window runs on the UI thread, so do the moves from a helper thread.
pub fn drag_mouse(x: i32, y: i32, dx: i32, dy: i32) {
    move_cursor(x, y);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        mouse(MOUSEEVENTF_LEFTDOWN);
        for i in 1..=10 {
            std::thread::sleep(std::time::Duration::from_millis(40));
            move_cursor(x + dx * i / 10, y + dy * i / 10);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        mouse(MOUSEEVENTF_LEFTUP);
    });
}

/// Starts a second copy of this program in `--plain` mode: a stand-in "other app" the spike owns
/// (never touch the user's own windows).
pub fn spawn_other() -> Option<std::process::Child> {
    let exe = std::env::current_exe().ok()?;
    Command::new(exe).arg("--plain").stdout(Stdio::null()).spawn().ok()
}
pub fn find_window(title: &str) -> isize {
    let t: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    for _ in 0..30 {
        let w = unsafe { FindWindowW(std::ptr::null(), t.as_ptr()) };
        if !w.is_null() { return w as isize; }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    0
}
pub fn move_to(hwnd: isize, x: i32, y: i32) {
    unsafe { SetWindowPos(h(hwnd), std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
}

/// Names of taskbar buttons that contain `needle` (UI Automation over the Windows taskbar).
pub fn taskbar_buttons(needle: &str) -> String {
    let ps = format!("Add-Type -AssemblyName UIAutomationClient; $root=[System.Windows.Automation.AutomationElement]::RootElement; $tray=$root.FindFirst('Children',(New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty,'Shell_TrayWnd'))); $all=$tray.FindAll('Descendants',[System.Windows.Automation.Condition]::TrueCondition); $n=0; $hit=@(); foreach($e in $all){{ $n++; if($e.Current.Name -like '*{needle}*'){{ $hit+=$e.Current.Name }} }}; \"taskbar elements=$n matches=[$($hit -join '; ')]\"");
    Command::new("powershell").args(["-NoProfile", "-Command", &ps]).output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

/// Picture of one screen rectangle through .NET CopyFromScreen (GDI): the PrintScreen path.
pub fn shot(path: &str, x: i32, y: i32, w: i32, hh: i32) {
    let ps = format!("Add-Type -AssemblyName System.Drawing; $bmp=New-Object System.Drawing.Bitmap {w},{hh}; $g=[System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen({x},{y},0,0,$bmp.Size); $bmp.Save('{path}')");
    let _ = Command::new("powershell").args(["-NoProfile", "-Command", &ps]).status();
}
