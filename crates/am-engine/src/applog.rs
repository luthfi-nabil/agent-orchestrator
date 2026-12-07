//! The app log and the crash file (milestone 9, plan-m9.md 2.2).
//!
//! The release build has no console. This module writes what would have gone to one:
//! `%APPDATA%\AgentMonitor\logs\app-<date>.log` (7 files kept) holds start-up, panics, engine
//! warnings and helper failures, and `crash-<time>.txt` holds the message and backtrace of a
//! panic. Neither holds a secret (the same mask as `log.jsonl`) or terminal content.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};

/// App log files kept.
pub const KEEP_FILES: usize = 7;

/// `%APPDATA%\AgentMonitor\logs` (or the same folder under `$HOME/.config` off Windows).
pub fn default_dir() -> PathBuf {
    am_core::appstate::default_path()
        .parent()
        .map(|p| p.join("logs"))
        .unwrap_or_else(|| PathBuf::from("logs"))
}

/// A writer that masks registered secret values on every write.
struct Masked(Arc<Mutex<File>>);

impl Write for Masked {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let text = String::from_utf8_lossy(buf);
        let masked = am_core::eventlog::mask_text(&text);
        let mut f = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f.write_all(masked.as_bytes())?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).flush()
    }
}

#[derive(Clone)]
struct MakeMasked(Arc<Mutex<File>>);

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for MakeMasked {
    type Writer = Masked;
    fn make_writer(&'a self) -> Self::Writer {
        Masked(self.0.clone())
    }
}

/// Delete the oldest `app-*.log` files beyond [`KEEP_FILES`].
pub fn prune(dir: &Path) {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("app-") && n.ends_with(".log"))
        })
        .collect();
    files.sort(); // the date is in the name
    while files.len() > KEEP_FILES {
        let old = files.remove(0);
        let _ = fs::remove_file(old); // harmless: an old log that cannot be removed is left; nothing depends on it
    }
}

/// A write of data that failed where no floor can show it: the failure goes to the app log
/// with its code instead of being dropped. Returns whether it worked.
pub(crate) fn warn_err<T, E: std::fmt::Display>(
    code: &'static str,
    what: &str,
    r: Result<T, E>,
) -> bool {
    match r {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(code, "{what}: {e}");
            false
        }
    }
}

static INIT: Once = Once::new();

/// Start logging to `dir` and install the panic hook. Safe to call more than once; only the
/// first call has an effect. `on_panic` gets the first line of a panic message (the app shows
/// it; the engine thread has its own report).
pub fn init(
    dir: &Path,
    on_panic: Option<Arc<dyn Fn(String) + Send + Sync>>,
) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    prune(dir);
    let name = format!("app-{}.log", chrono::Utc::now().format("%Y-%m-%d"));
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(name))?;
    let writer = MakeMasked(Arc::new(Mutex::new(file)));
    let dir_for_hook = dir.to_path_buf();
    INIT.call_once(|| {
        let sub = tracing_subscriber::fmt()
            .with_writer(writer)
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .finish();
        if tracing::subscriber::set_global_default(sub).is_err() {
            return; // another subscriber is installed (a test); keep it
        }
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let text = write_crash(&dir_for_hook, info);
            tracing::error!("panic: {}", text.lines().next().unwrap_or(""));
            if let Some(f) = &on_panic {
                f(text.lines().next().unwrap_or("").to_owned());
            }
            prev(info);
        }));
    });
    tracing::info!("app log started");
    Ok(())
}

/// Write `crash-<time>.txt` with the message, where it happened and a backtrace. Returns the
/// message text.
pub fn write_crash(dir: &Path, info: &std::panic::PanicHookInfo<'_>) -> String {
    let msg = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".into());
    let at = info
        .location()
        .map(|l| format!("{}:{}", l.file(), l.line()))
        .unwrap_or_default();
    let bt = std::backtrace::Backtrace::force_capture();
    let thread = std::thread::current().name().unwrap_or("?").to_owned();
    let body = am_core::eventlog::mask_text(&format!("{msg}\nat {at}\nthread {thread}\n\n{bt}\n"));
    let name = format!(
        "crash-{}.txt",
        chrono::Utc::now().format("%Y%m%dT%H%M%S%3fZ")
    );
    // harmless: a later write into it reports its own failure
    let _ = fs::create_dir_all(dir);
    if let Err(e) = fs::write(dir.join(name), &body) {
        eprintln!("cannot write the crash file: {e}"); // the last place left to say it
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_seven_logs_are_kept() {
        let d = std::env::temp_dir().join(format!("am-applog-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        for day in 1..=10 {
            fs::write(d.join(format!("app-2026-11-{day:02}.log")), "x").unwrap();
        }
        fs::write(d.join("crash-1.txt"), "keep").unwrap();
        prune(&d);
        let n = fs::read_dir(&d).unwrap().count();
        assert_eq!(n, KEEP_FILES + 1);
        assert!(!d.join("app-2026-11-01.log").exists());
        assert!(d.join("app-2026-11-10.log").exists());
        assert!(d.join("crash-1.txt").exists());
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_panic_writes_a_crash_file_with_message_and_backtrace() {
        let d = std::env::temp_dir().join(format!("am-crash-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_dir_all(&d);
        let dir = d.clone();
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            write_crash(&dir, info);
        }));
        // harmless: test code
        let _ = std::panic::catch_unwind(|| panic!("boom-m9"));
        std::panic::set_hook(prev);
        let f = fs::read_dir(&d)
            .unwrap()
            .flatten()
            .next()
            .expect("crash file");
        let text = fs::read_to_string(f.path()).unwrap();
        assert!(text.starts_with("boom-m9"));
        assert!(text.contains("thread"));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_dir_all(&d);
    }
}
