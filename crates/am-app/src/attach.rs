//! Ways an attachment gets into the composer (plan 3.10, M6-F02): file and folder pickers, a
//! pasted clipboard image saved as a draft file, and cleanup of old draft files. The UI never
//! writes floor files; the engine copies from these paths at send time.

use std::path::PathBuf;

use crate::composer::drafts_dir;

/// "Pick files or images" (several at once).
pub async fn pick_files() -> Vec<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Attach files or images")
        .pick_files()
        .await
        .map(|v| v.into_iter().map(|h| h.path().to_path_buf()).collect())
        .unwrap_or_default()
}

/// "Pick a folder": passed to the agent as a path, not copied.
pub async fn pick_folder() -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Attach a folder (passed as a path)")
        .pick_folder()
        .await
        .map(|h| h.path().to_path_buf())
}

/// An image on the clipboard saved as `pasted-<time>.png` in the drafts folder; `None` when the
/// clipboard holds no image. Windows reads the clipboard through PowerShell (no extra crate).
pub async fn paste_image() -> Option<PathBuf> {
    let dir = drafts_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let file = dir.join(format!(
        "pasted-{}.png",
        chrono::Local::now().format("%H%M%S")
    ));
    save_clipboard_image(&file).then_some(file)
}

#[cfg(windows)]
fn save_clipboard_image(file: &std::path::Path) -> bool {
    use std::os::windows::process::CommandExt;
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; \
         $i=[System.Windows.Forms.Clipboard]::GetImage(); \
         if($i -ne $null){{$i.Save('{}',[System.Drawing.Imaging.ImageFormat]::Png); 'ok'}}",
        file.display().to_string().replace('\'', "''")
    );
    std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "ok")
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn save_clipboard_image(_file: &std::path::Path) -> bool {
    false
}
