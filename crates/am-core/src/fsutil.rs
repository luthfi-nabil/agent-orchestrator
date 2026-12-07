//! Atomic file writes: write a temp file in the same folder, then rename.

use crate::error::{Error, Result};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write `bytes` to `path` so a reader never sees a half-written file.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = parent.join(format!(".{name}.{}.{n}.tmp", std::process::id()));
    {
        let mut f = fs::File::create(&tmp).map_err(|e| Error::io(&tmp, e))?;
        f.write_all(bytes).map_err(|e| Error::io(&tmp, e))?;
        f.sync_all().map_err(|e| Error::io(&tmp, e))?;
    }
    replace(&tmp, path)
}

fn replace(tmp: &Path, dest: &Path) -> Result<()> {
    // std::fs::rename replaces an existing file on both Unix and Windows.
    // On Windows it can fail transiently if a reader holds the file; retry briefly.
    let mut last = None;
    for _ in 0..20 {
        match fs::rename(tmp, dest) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }
    // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
    let _ = fs::remove_file(tmp);
    Err(Error::io(dest, last.unwrap()))
}

pub fn atomic_write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<()> {
    let mut s = serde_json::to_string_pretty(value).map_err(|e| Error::json(path, e))?;
    s.push('\n');
    atomic_write(path, s.as_bytes())
}

pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let s = fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
    serde_json::from_str(&s).map_err(|e| Error::json(path, e))
}

/// Append one line (adds `\n`). Used by the event log.
pub fn append_line(path: &Path, line: &str) -> Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| Error::io(p, e))?;
    }
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| Error::io(path, e))?;
    let mut buf = String::with_capacity(line.len() + 1);
    buf.push_str(line);
    buf.push('\n');
    f.write_all(buf.as_bytes()).map_err(|e| Error::io(path, e))
}

/// Append `line` to `path`; when the file already holds `max_bytes` or more, first shift it to
/// `<stem>.1.<ext>`, the older ones one place further, and drop the one past `keep`. Shared by the
/// event log and the activity logs (milestone 12, F20.4b).
pub fn append_rotating(path: &Path, line: &str, max_bytes: u64, keep: usize) -> Result<()> {
    if fs::metadata(path).is_ok_and(|m| m.len() >= max_bytes) {
        let old = |n: usize| rotated_name(path, n);
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_file(old(keep));
        for n in (1..keep).rev() {
            let from = old(n);
            if from.exists() {
                fs::rename(&from, old(n + 1)).map_err(|e| Error::io(&from, e))?;
            }
        }
        fs::rename(path, old(1)).map_err(|e| Error::io(path, e))?;
    }
    append_line(path, line)
}

/// `dir/name.jsonl` -> `dir/name.<n>.jsonl`.
pub fn rotated_name(path: &Path, n: usize) -> std::path::PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    path.with_file_name(format!("{stem}.{n}{ext}"))
}

/// The one clock string of the app: UTC, RFC 3339, milliseconds, `Z` (A11).
pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// A file that does not parse is kept for the user as `<name>.corrupt-<time>` and the caller goes
/// on with a default. Nothing is ever silently replaced by an empty file (H3f). Returns the new
/// path, or `None` when the file could not be moved.
pub fn quarantine(path: &Path) -> Option<std::path::PathBuf> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%3fZ");
    let to = path.with_file_name(format!("{name}.corrupt-{stamp}"));
    fs::rename(path, &to).ok().map(|_| to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_replaces_and_leaves_no_temp() {
        let d = tempdir();
        let p = d.join("a").join("f.txt");
        atomic_write(&p, b"one").unwrap();
        atomic_write(&p, b"two").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "two");
        let n = fs::read_dir(p.parent().unwrap()).unwrap().count();
        assert_eq!(n, 1, "temp file must be gone");
    }

    #[test]
    fn append_lines() {
        let d = tempdir();
        let p = d.join("log.jsonl");
        append_line(&p, "a").unwrap();
        append_line(&p, "b").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "a\nb\n");
    }

    #[test]
    fn append_rotating_keeps_the_limit() {
        let d = tempdir();
        let p = d.join("a.jsonl");
        for i in 0..20 {
            append_rotating(&p, &format!("{{\"n\":{i}}}"), 30, 2).unwrap();
        }
        assert!(rotated_name(&p, 1).exists() && rotated_name(&p, 2).exists());
        assert!(!rotated_name(&p, 3).exists());
    }

    pub(crate) fn tempdir() -> std::path::PathBuf {
        crate::testutil::tempdir()
    }
}
