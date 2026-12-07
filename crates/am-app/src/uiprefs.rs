//! Small UI preferences kept across restarts: where the agent terminal sits in the agent view
//! (Bottom or Right of the list). Like `winstate.rs`, the UI owns its own file
//! (`%APPDATA%\AgentMonitor\ui.json`); `app.json` has one writer, the engine.
//! Other keys in the file are kept when one is saved.

use std::path::{Path, PathBuf};

/// Where the terminal sits next to the agent list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TermDock {
    /// Under the list (the original layout).
    #[default]
    Bottom,
    /// Beside the list, on its right.
    Right,
}

impl TermDock {
    pub fn key(self) -> &'static str {
        match self {
            TermDock::Bottom => "bottom",
            TermDock::Right => "right",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        match s {
            "bottom" => Some(TermDock::Bottom),
            "right" => Some(TermDock::Right),
            _ => None,
        }
    }
}

pub fn default_path() -> PathBuf {
    am_core::appstate::default_path().with_file_name("ui.json")
}

/// The saved dock; Bottom when the file is missing, unreadable or holds an unknown word.
pub fn load_dock(path: &Path) -> TermDock {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("term_dock")?.as_str().and_then(TermDock::from_key))
        .unwrap_or_default()
}

/// The saved composer box height (px); `None` when never set (the box grows with the text).
pub fn load_composer_h(path: &Path) -> Option<f32> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("composer_h")?.as_f64())
        .map(|h| h as f32)
        .filter(|h| h.is_finite() && *h > 0.0)
}

/// Save the composer box height; `None` removes it. Keeps the other keys.
pub fn save_composer_h(path: &Path, h: Option<f32>) -> std::io::Result<()> {
    save_key(path, "composer_h", h.map(|h| serde_json::json!(h.round())))
}

/// Temp file, then rename: a kill in between leaves the old file. Keeps unknown keys.
pub fn save_dock(path: &Path, dock: TermDock) -> std::io::Result<()> {
    save_key(path, "term_dock", Some(serde_json::json!(dock.key())))
}

fn save_key(path: &Path, key: &str, value: Option<serde_json::Value>) -> std::io::Result<()> {
    let mut v = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}));
    match value {
        Some(x) => v[key] = x,
        None => {
            if let Some(o) = v.as_object_mut() {
                o.remove(key);
            }
        }
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.am-tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(&v).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-uiprefs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("ui.json")
    }

    #[test]
    fn missing_file_means_bottom() {
        assert_eq!(load_dock(&tmp("missing")), TermDock::Bottom);
    }

    #[test]
    fn the_dock_survives_a_restart_and_other_keys_stay() {
        let p = tmp("roundtrip");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, r#"{"other": 7}"#).unwrap();
        save_dock(&p, TermDock::Right).unwrap();
        assert_eq!(load_dock(&p), TermDock::Right);
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["other"], 7);
        save_dock(&p, TermDock::Bottom).unwrap();
        assert_eq!(load_dock(&p), TermDock::Bottom);
    }

    #[test]
    fn the_composer_height_survives_a_restart_and_leaves_the_dock_alone() {
        let p = tmp("composer");
        assert_eq!(load_composer_h(&p), None);
        save_dock(&p, TermDock::Right).unwrap();
        save_composer_h(&p, Some(140.0)).unwrap();
        assert_eq!(load_composer_h(&p), Some(140.0));
        assert_eq!(load_dock(&p), TermDock::Right);
        save_composer_h(&p, None).unwrap();
        assert_eq!(load_composer_h(&p), None);
        assert_eq!(load_dock(&p), TermDock::Right);
    }

    #[test]
    fn a_broken_file_falls_back_to_bottom() {
        let p = tmp("broken");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "not json").unwrap();
        assert_eq!(load_dock(&p), TermDock::Bottom);
        // And saving over it repairs it.
        save_dock(&p, TermDock::Right).unwrap();
        assert_eq!(load_dock(&p), TermDock::Right);
    }
}
