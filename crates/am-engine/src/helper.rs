//! Where the console helper `am-helper.exe` is (milestone 9, plan-m9.md 2.5).
//!
//! Agent CLIs call the helper for hooks and for `secret run`. It sits beside the app. The path
//! is rewritten into every agent's generated settings at each start, so a folder that was moved
//! works after the next start. A build with no helper beside it (a debug build) falls back to
//! `agent-monitor hook`, which forwards to the same code.

use std::path::{Path, PathBuf};

/// File name of the helper.
pub const HELPER_NAME: &str = if cfg!(windows) {
    "am-helper.exe"
} else {
    "am-helper"
};

/// The helper beside `app_exe`, when it exists.
pub fn helper_beside(app_exe: &Path) -> Option<PathBuf> {
    let p = app_exe.parent()?.join(HELPER_NAME);
    p.is_file().then_some(p)
}

/// The program the hooks call: the helper beside the running app, else the app itself.
pub fn hook_program() -> PathBuf {
    match std::env::current_exe() {
        Ok(exe) => helper_beside(&exe).unwrap_or(exe),
        Err(_) => PathBuf::from("agent-monitor"),
    }
}

/// `program` in double quotes, ready to put in front of `secret run ...` (M8-4). The packaged
/// `agent-monitor.exe` is a windowed program and is on no agent's PATH; the helper is the
/// console program that waits for the command, shows its output and passes its exit code.
pub fn command_with(program: &Path) -> String {
    format!("\"{}\"", program.display())
}

/// [`command_with`] for the program the hooks call.
pub fn secret_command() -> String {
    command_with(&hook_program())
}

/// A packaged (release) app with no helper beside it loses its telemetry silently; this names
/// the missing file instead (H4h). `None` when all is well or in a debug build.
pub fn missing_helper_message() -> Option<String> {
    if cfg!(debug_assertions) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    if helper_beside(&exe).is_some() {
        return None;
    }
    Some(format!(
        "{HELPER_NAME} is missing beside the app ({}). Agents report no tokens, cost or tool use until it is put back.",
        exe.parent().map(|p| p.display().to_string()).unwrap_or_default()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_is_the_full_quoted_path() {
        let c = command_with(Path::new(r"C:\Program Files\Agent Monitor\am-helper.exe"));
        assert_eq!(c, r#""C:\Program Files\Agent Monitor\am-helper.exe""#);
    }

    #[test]
    fn the_helper_is_found_beside_the_app_and_not_elsewhere() {
        let d = std::env::temp_dir().join(format!("am-helper-find-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let app = d.join("agent-monitor.exe");
        assert!(helper_beside(&app).is_none());
        std::fs::write(d.join(HELPER_NAME), "x").unwrap();
        assert_eq!(helper_beside(&app), Some(d.join(HELPER_NAME)));
        let _ = std::fs::remove_dir_all(&d); // temp test folder
    }
}
