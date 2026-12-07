//! F15.6: mark an agent's folder as trusted in Claude Code's own config, so the CLI does not stop
//! at "Do you trust this folder?".
//!
//! `~/.claude.json` is rewritten by every running Claude Code session, so an atomic rename alone
//! can still lose another writer's update (review R0.2). The write therefore: reads the file,
//! merges only `projects["<folder>"].hasTrustDialogAccepted = true` (both `D:\x` and `D:/x`
//! spellings), re-checks the file's modified time and size just before the rename, retries from
//! the read when it changed, and keeps one backup (`.claude.json.am-backup`, first write only).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Map, Value};

const KEY: &str = "hasTrustDialogAccepted";
/// Extra tries of the final rename when Windows says access denied.
const RENAME_RETRIES: usize = 8;
const MAX_TRIES: usize = 8;

/// `%USERPROFILE%\.claude.json` (or `$HOME/.claude.json`).
pub fn default_claude_json() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|h| !h.is_empty())?;
    Some(PathBuf::from(home).join(".claude.json"))
}

/// The two spellings Claude Code may key a Windows folder by: `D:\a\b` and `D:/a/b`.
/// On other systems (no backslash) both are the same single key.
pub fn folder_keys(folder: &Path) -> Vec<String> {
    let raw = folder.to_string_lossy();
    let raw = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let raw = if raw.len() > 1 {
        raw.trim_end_matches(['\\', '/'])
    } else {
        raw
    };
    let back = raw.replace('/', "\\");
    let fwd = raw.replace('\\', "/");
    let mut out = vec![];
    if back != fwd && raw.contains('\\') || raw.contains(':') {
        out.push(back);
    }
    if !out.contains(&fwd) {
        out.push(fwd);
    }
    if out.is_empty() {
        out.push(raw.to_owned());
    }
    out
}

/// Pure merge: set the key for each spelling. Returns true when something changed.
fn merge(root: &mut Value, keys: &[String]) -> io::Result<bool> {
    let obj = root.as_object_mut().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "claude.json is not an object")
    })?;
    let projects = obj
        .entry("projects")
        .or_insert_with(|| Value::Object(Map::new()));
    let projects = projects
        .as_object_mut()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "projects is not an object"))?;
    let mut changed = false;
    for k in keys {
        let entry = projects
            .entry(k.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        let Some(e) = entry.as_object_mut() else {
            // A non-object entry is not ours to replace.
            continue;
        };
        if e.get(KEY) != Some(&Value::Bool(true)) {
            e.insert(KEY.to_owned(), Value::Bool(true));
            changed = true;
        }
    }
    Ok(changed)
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Mark `folder` trusted in the config at `path`. `Ok(true)` when the file was written,
/// `Ok(false)` when it was already trusted. A file that does not parse is left untouched (error).
pub fn mark_trusted(path: &Path, folder: &Path) -> io::Result<bool> {
    mark_trusted_hooked(path, folder, &mut || {})
}

/// Same for several folders in one read-merge-write: every folder Claude Code will see
/// (working folder and each `--add-dir`). `Ok(true)` when the file was written.
pub fn mark_trusted_many(path: &Path, folders: &[&Path]) -> io::Result<bool> {
    mark_many_hooked(path, folders, &mut || {})
}

/// Same, with a hook run between the merge and the final re-check (tests use it to play a
/// concurrent writer).
pub fn mark_trusted_hooked(
    path: &Path,
    folder: &Path,
    before_commit: &mut dyn FnMut(),
) -> io::Result<bool> {
    mark_many_hooked(path, &[folder], before_commit)
}

fn mark_many_hooked(
    path: &Path,
    folders: &[&Path],
    before_commit: &mut dyn FnMut(),
) -> io::Result<bool> {
    let mut keys: Vec<String> = vec![];
    for f in folders {
        for k in folder_keys(f) {
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    for _ in 0..MAX_TRIES {
        let seen = stamp(path);
        let mut root: Value = match fs::read_to_string(path) {
            Ok(t) if t.trim().is_empty() => Value::Object(Map::new()),
            Ok(t) => serde_json::from_str(&t)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Value::Object(Map::new()),
            Err(e) => return Err(e),
        };
        if !merge(&mut root, &keys)? {
            return Ok(false);
        }
        let body = serde_json::to_vec_pretty(&root)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        let tmp = dir.join(format!(
            ".claude.json.am-tmp-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        // A custom config path may sit in a folder that does not exist yet (M4-RR3).
        fs::create_dir_all(dir)?;
        fs::write(&tmp, &body)?;
        before_commit();
        if stamp(path) != seen {
            // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
            let _ = fs::remove_file(&tmp);
            continue;
        }
        if seen.is_some() {
            let bak = path.with_file_name(".claude.json.am-backup");
            if !bak.exists() {
                // harmless: a missing backup does not stop the trust write
                let _ = fs::copy(path, &bak);
            }
        }
        // Windows refuses the rename while the CLI holds the file open without
        // FILE_SHARE_DELETE: try again a few times before giving up (M4-RR3).
        let mut renamed = fs::rename(&tmp, path);
        for _ in 0..RENAME_RETRIES {
            match &renamed {
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                    std::thread::sleep(std::time::Duration::from_millis(60));
                    renamed = fs::rename(&tmp, path);
                }
                _ => break,
            }
        }
        if let Err(e) = renamed {
            let _ = fs::remove_file(&tmp); // harmless: best effort: the temp file is ours
            return Err(e);
        }
        return Ok(true);
    }
    Err(io::Error::other(
        "claude.json kept changing; gave up after retries",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-trust-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn keys_cover_both_spellings() {
        let k = folder_keys(Path::new(r"D:\Koding\Agent Monitor\"));
        assert_eq!(
            k,
            vec![
                r"D:\Koding\Agent Monitor".to_owned(),
                "D:/Koding/Agent Monitor".to_owned()
            ]
        );
        let k = folder_keys(Path::new(r"\\?\D:\x"));
        assert_eq!(k, vec![r"D:\x".to_owned(), "D:/x".to_owned()]);
        assert_eq!(
            folder_keys(Path::new("/home/a/b")),
            vec!["/home/a/b".to_owned()]
        );
    }

    #[test]
    fn merges_only_the_trust_key() {
        let d = tmpdir("merge");
        let f = d.join(".claude.json");
        let orig = json!({
            "numStartups": 7,
            "projects": {
                r"D:\a": { "allowedTools": ["x"], "hasTrustDialogAccepted": false },
                "D:/other": { "lastCost": 1.5 }
            },
            "oauthAccount": { "email": "keep" }
        });
        fs::write(&f, serde_json::to_vec(&orig).unwrap()).unwrap();
        assert!(mark_trusted(&f, Path::new(r"D:\a")).unwrap());
        let now: Value = serde_json::from_slice(&fs::read(&f).unwrap()).unwrap();
        assert_eq!(now["projects"][r"D:\a"]["hasTrustDialogAccepted"], true);
        assert_eq!(now["projects"]["D:/a"]["hasTrustDialogAccepted"], true);
        assert_eq!(now["projects"][r"D:\a"]["allowedTools"], json!(["x"]));
        assert_eq!(now["projects"]["D:/other"], orig["projects"]["D:/other"]);
        assert_eq!(now["numStartups"], 7);
        assert_eq!(now["oauthAccount"], orig["oauthAccount"]);
        // Second call: nothing to write.
        assert!(!mark_trusted(&f, Path::new(r"D:\a")).unwrap());
        // One backup of the original.
        let bak: Value =
            serde_json::from_slice(&fs::read(d.join(".claude.json.am-backup")).unwrap()).unwrap();
        assert_eq!(bak, orig);
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn many_folders_in_one_write_keep_other_keys() {
        let d = tmpdir("many");
        let f = d.join(".claude.json");
        fs::write(&f, r#"{"numStartups":3,"projects":{"D:/a":{"x":1}}}"#).unwrap();
        let folders = [
            Path::new(r"\\?\D:\a"),
            Path::new(r"\\?\D:\a\.agentmonitor\agents\w"),
            Path::new(r"D:\a\.agentmonitor"),
        ];
        assert!(mark_trusted_many(&f, &folders).unwrap());
        let now: Value = serde_json::from_slice(&fs::read(&f).unwrap()).unwrap();
        for k in [
            "D:/a",
            r"D:\a",
            "D:/a/.agentmonitor/agents/w",
            r"D:\a\.agentmonitor",
        ] {
            assert_eq!(now["projects"][k]["hasTrustDialogAccepted"], true, "{k}");
        }
        assert_eq!(now["projects"]["D:/a"]["x"], 1);
        assert_eq!(now["numStartups"], 3);
        assert!(
            !now["projects"]
                .as_object()
                .unwrap()
                .keys()
                .any(|k| k.contains('?')),
            "no verbatim-prefix key"
        );
        assert!(!mark_trusted_many(&f, &folders).unwrap());
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn creates_missing_file_and_leaves_no_temp_files() {
        let d = tmpdir("create");
        let f = d.join(".claude.json");
        assert!(mark_trusted(&f, Path::new(r"D:\n")).unwrap());
        let now: Value = serde_json::from_slice(&fs::read(&f).unwrap()).unwrap();
        assert_eq!(now["projects"]["D:/n"]["hasTrustDialogAccepted"], true);
        let names: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![".claude.json".to_owned()]);
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn unparseable_file_is_left_alone() {
        let d = tmpdir("bad");
        let f = d.join(".claude.json");
        fs::write(&f, "{ not json").unwrap();
        assert!(mark_trusted(&f, Path::new(r"D:\a")).is_err());
        assert_eq!(fs::read_to_string(&f).unwrap(), "{ not json");
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn concurrent_writer_is_not_lost() {
        let d = tmpdir("race");
        let f = d.join(".claude.json");
        fs::write(&f, r#"{"projects":{},"counter":1}"#).unwrap();
        let mut fired = false;
        let f2 = f.clone();
        let wrote = mark_trusted_hooked(&f, Path::new(r"D:\a"), &mut || {
            if !fired {
                fired = true;
                // Another Claude session rewrites the file between our read and our rename.
                std::thread::sleep(std::time::Duration::from_millis(30));
                fs::write(&f2, r#"{"projects":{},"counter":2,"extra":true}"#).unwrap();
            }
        })
        .unwrap();
        assert!(wrote);
        let now: Value = serde_json::from_slice(&fs::read(&f).unwrap()).unwrap();
        assert_eq!(now["counter"], 2, "other writer's update kept");
        assert_eq!(now["extra"], true);
        assert_eq!(now["projects"]["D:/a"]["hasTrustDialogAccepted"], true);
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = fs::remove_dir_all(d);
    }
}
