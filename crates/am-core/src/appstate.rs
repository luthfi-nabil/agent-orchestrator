//! Machine-wide app state in `%APPDATA%\AgentMonitor\app.json` (plan.md sections 2.4 and 3.8):
//! open tabs in order, the active tab, recently closed tabs and recent folders.
//!
//! Other owners keep their own keys in the same file (provider settings, window state). Unknown
//! keys are kept word for word when this module saves.

use crate::error::{Error, Result};
use crate::fsutil::{atomic_write_json, read_json};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub const LEGACY_DEFAULT_MAX_TABS: usize = 8;
pub const DEFAULT_MAX_TABS: usize = 20;
pub const RECENTLY_CLOSED_KEEP: usize = 10;
pub const RECENT_FOLDERS_KEEP: usize = 20;

fn default_max_tabs() -> usize {
    DEFAULT_MAX_TABS
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppState {
    /// Folders of the open tabs, left to right.
    #[serde(default)]
    pub tabs: Vec<String>,
    /// Folder of the tab in front (one of `tabs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// Most recent first.
    #[serde(default)]
    pub recently_closed: Vec<String>,
    /// Most recent first.
    #[serde(default)]
    pub recent_folders: Vec<String>,
    #[serde(default = "default_max_tabs")]
    pub max_tabs: usize,
    /// Per folder: may the orchestrator add automations on its own (milestone 8)? A missing
    /// entry means `Ask`. Outside the floor on purpose, so no agent can switch it.
    #[serde(default, rename = "automationApproval")]
    pub automation_approval: std::collections::BTreeMap<String, ApprovalSetting>,
    /// Port of the webhook listener (127.0.0.1 only).
    #[serde(default = "default_webhook_port", rename = "webhookPort")]
    pub webhook_port: u16,
    /// Names of saved secrets; never the values.
    #[serde(default, rename = "secretNames")]
    pub secret_names: Vec<String>,
    /// A mission due more than this many seconds ago becomes pending.
    #[serde(default = "default_late_grace", rename = "lateGraceSecs")]
    pub late_grace_secs: u64,
    /// M16: when true, a failed queue delivery stays marked Failed without pausing or blocking
    /// subsequent queued items. Default false (preserves Feature 12 pause-on-failure).
    #[serde(default, rename = "queueContinueOnFailure")]
    pub queue_continue_on_failure: bool,
    /// M24.1: folders where the user dismissed the missing-workflow-file banner/flag.
    #[serde(default, rename = "workflowFlagDismissed")]
    pub workflow_flag_dismissed: Vec<String>,
    /// M24b: remembered moved-window size & position per project folder.
    #[serde(default, rename = "movedWindows")]
    pub moved_windows: std::collections::BTreeMap<String, MovedWinPlace>,
    /// M23c (Decision 4): keep background tabs asleep (no spawned CLI processes) at app start.
    #[serde(default = "default_true", rename = "sleepBackgroundTabsOnStart")]
    pub sleep_background_tabs_on_start: bool,
    /// Keys owned by other parts of the app; kept as they are.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Saved geometry of a folder's moved floor window (M24b, Decision D3).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MovedWinPlace {
    pub w: f32,
    pub h: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    #[serde(default)]
    pub maximized: bool,
}

/// The "Ask me first" / "No approval" setting of one folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalSetting {
    #[default]
    Ask,
    None,
}

fn default_webhook_port() -> u16 {
    crate::automation::DEFAULT_WEBHOOK_PORT
}

fn default_late_grace() -> u64 {
    crate::automation::DEFAULT_LATE_GRACE_SECS
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            tabs: vec![],
            active: None,
            recently_closed: vec![],
            recent_folders: vec![],
            max_tabs: DEFAULT_MAX_TABS,
            automation_approval: Default::default(),
            webhook_port: default_webhook_port(),
            secret_names: vec![],
            late_grace_secs: default_late_grace(),
            queue_continue_on_failure: false,
            workflow_flag_dismissed: vec![],
            moved_windows: Default::default(),
            sleep_background_tabs_on_start: true,
            extra: Map::new(),
        }
    }
}

/// Two spellings of one folder: separators, trailing slash, `\\?\` prefix and (on Windows) case.
pub fn same_folder(a: &str, b: &str) -> bool {
    norm(a) == norm(b)
}

fn norm(p: &str) -> String {
    let mut s = p.replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_owned();
    }
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    if cfg!(windows) {
        s = s.to_lowercase();
    }
    s
}

/// The `AM_DATA_DIR` override (M20: Docker mounts one persistent data volume). `None` when unset or empty.
pub fn data_dir_override() -> Option<PathBuf> {
    std::env::var_os("AM_DATA_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The folder that holds `app.json`, `limits.json`, `automations/`, `logs/`, `secrets.enc`:
/// `$AM_DATA_DIR`, else `%APPDATA%\AgentMonitor`, else `$XDG_CONFIG_HOME/AgentMonitor` or
/// `$HOME/.config/AgentMonitor`.
pub fn data_dir() -> PathBuf {
    if let Some(d) = data_dir_override() {
        return d;
    }
    let base = std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("AgentMonitor")
}

/// `<data dir>/app.json` (`%APPDATA%\AgentMonitor\app.json` on Windows).
pub fn default_path() -> PathBuf {
    data_dir().join("app.json")
}

/// One lock for every read-modify-write of `app.json` in this process (S8): the UI thread saves the
/// window place of the suggestions window, the engine thread saves the tabs; each loads the whole
/// file, changes its keys and writes it back, so without this a save in between is lost. Hold the
/// guard from the load to the save, and never while waiting for anything else.
static APP_JSON_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn lock_app_json() -> std::sync::MutexGuard<'static, ()> {
    APP_JSON_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl AppState {
    /// A missing file is an empty state; an unreadable one is an error (never silently reset).
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let mut state: Self = read_json(path)?;
        if state.max_tabs == LEGACY_DEFAULT_MAX_TABS {
            state.max_tabs = DEFAULT_MAX_TABS;
        }
        Ok(state)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        atomic_write_json(path, self)
    }

    /// The approval setting of a folder (spelling of the path does not matter).
    pub fn approval_for(&self, folder: &str) -> ApprovalSetting {
        self.automation_approval
            .iter()
            .find(|(k, _)| same_folder(k, folder))
            .map(|(_, v)| *v)
            .unwrap_or_default()
    }

    pub fn set_approval(&mut self, folder: &str, setting: ApprovalSetting) {
        self.automation_approval
            .retain(|k, _| !same_folder(k, folder));
        if setting != ApprovalSetting::Ask {
            self.automation_approval.insert(folder.to_owned(), setting);
        }
    }

    /// Whether the missing-workflow-file flag has been dismissed for `folder` (M24.1).
    pub fn is_workflow_flag_dismissed(&self, folder: &str) -> bool {
        self.workflow_flag_dismissed
            .iter()
            .any(|f| same_folder(f, folder))
    }

    /// Dismiss or re-enable the missing-workflow-file flag for `folder` (M24.1).
    pub fn set_workflow_flag_dismissed(&mut self, folder: &str, dismissed: bool) {
        self.workflow_flag_dismissed
            .retain(|f| !same_folder(f, folder));
        if dismissed {
            self.workflow_flag_dismissed.push(folder.to_owned());
        }
    }

    /// Saved moved-window geometry for `folder`, matching across path spellings (M24b, D3).
    pub fn moved_window_for(&self, folder: &str) -> Option<MovedWinPlace> {
        self.moved_windows
            .iter()
            .find(|(k, _)| same_folder(k, folder))
            .map(|(_, v)| *v)
    }

    /// Remember the moved-window geometry for `folder` (M24b, D3).
    pub fn set_moved_window(&mut self, folder: &str, place: MovedWinPlace) {
        self.moved_windows.retain(|k, _| !same_folder(k, folder));
        self.moved_windows.insert(folder.to_owned(), place);
    }

    /// Remove any saved moved-window geometry for `folder` (M24b).
    pub fn remove_moved_window(&mut self, folder: &str) {
        self.moved_windows.retain(|k, _| !same_folder(k, folder));
    }

    pub fn is_open(&self, folder: &str) -> bool {
        self.tabs.iter().any(|t| same_folder(t, folder))
    }

    /// Add a tab at the end and make it active. A folder already open is refused (the caller
    /// brings that tab to the front).
    pub fn open_tab(&mut self, folder: &str) -> Result<()> {
        if self.is_open(folder) {
            return Err(Error::Exists(format!("folder {folder} is already open")));
        }
        if self.tabs.len() >= self.max_tabs {
            return Err(Error::Invalid(format!(
                "at most {} tabs can be open",
                self.max_tabs
            )));
        }
        self.tabs.push(folder.to_owned());
        self.active = Some(folder.to_owned());
        self.recently_closed.retain(|c| !same_folder(c, folder));
        self.recent_folders.retain(|c| !same_folder(c, folder));
        self.recent_folders.insert(0, folder.to_owned());
        self.recent_folders.truncate(RECENT_FOLDERS_KEEP);
        Ok(())
    }

    /// Close a tab: it moves to `recently_closed` and the neighbour becomes active.
    pub fn close_tab(&mut self, folder: &str) -> Result<()> {
        let pos = self
            .tabs
            .iter()
            .position(|t| same_folder(t, folder))
            .ok_or_else(|| Error::NotFound(format!("tab {folder}")))?;
        let closed = self.tabs.remove(pos);
        if self
            .active
            .as_deref()
            .is_some_and(|a| same_folder(a, &closed))
        {
            self.active = self.tabs.get(pos).or_else(|| self.tabs.last()).cloned();
        }
        self.recently_closed.insert(0, closed);
        self.recently_closed.truncate(RECENTLY_CLOSED_KEEP);
        Ok(())
    }

    /// The most recently closed tab, removed from the list (the caller then opens it).
    pub fn take_reopen(&mut self) -> Option<String> {
        if self.recently_closed.is_empty() {
            None
        } else {
            Some(self.recently_closed.remove(0))
        }
    }

    pub fn set_active(&mut self, folder: &str) -> Result<()> {
        let t = self
            .tabs
            .iter()
            .find(|t| same_folder(t, folder))
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("tab {folder}")))?;
        self.active = Some(t);
        Ok(())
    }

    /// Drag a tab from index `from` to index `to`.
    pub fn move_tab(&mut self, from: usize, to: usize) -> Result<()> {
        if from >= self.tabs.len() || to >= self.tabs.len() {
            return Err(Error::Invalid("tab position out of range".into()));
        }
        let t = self.tabs.remove(from);
        self.tabs.insert(to, t);
        Ok(())
    }

    /// Fix a loaded state: duplicates dropped, active must be an open tab, count within the limit.
    pub fn normalize(&mut self) {
        let mut seen: Vec<String> = vec![];
        self.tabs.retain(|t| {
            if seen.iter().any(|s| same_folder(s, t)) {
                false
            } else {
                seen.push(t.clone());
                true
            }
        });
        self.tabs.truncate(self.max_tabs.max(1));
        if !self
            .active
            .as_deref()
            .is_some_and(|a| self.tabs.iter().any(|t| same_folder(t, a)))
        {
            self.active = self.tabs.first().cloned();
        }
        self.recently_closed.truncate(RECENTLY_CLOSED_KEEP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;

    /// S8: two threads that each load the file, add a key and save it do not lose each other's key
    /// when both hold the app.json lock; and the lock is exclusive.
    #[test]
    fn the_app_json_lock_serialises_read_modify_write() {
        let d = tempdir();
        let p = d.join("app.json");
        {
            let _g = lock_app_json();
            assert!(
                APP_JSON_LOCK.try_lock().is_err(),
                "a second holder must wait"
            );
        }
        let workers: Vec<_> = (0..8)
            .map(|t| {
                let p = p.clone();
                std::thread::spawn(move || {
                    for n in 0..25 {
                        let _g = lock_app_json();
                        let mut s = AppState::load(&p).unwrap();
                        s.extra.insert(format!("k{t}-{n}"), serde_json::json!(n));
                        std::thread::yield_now();
                        s.save(&p).unwrap();
                    }
                })
            })
            .collect();
        for w in workers {
            w.join().unwrap();
        }
        assert_eq!(AppState::load(&p).unwrap().extra.len(), 8 * 25);
    }

    #[test]
    fn open_close_reopen_and_active() {
        let mut s = AppState::default();
        s.open_tab("D:\\a").unwrap();
        s.open_tab("D:\\b").unwrap();
        s.open_tab("D:\\c").unwrap();
        assert_eq!(s.active.as_deref(), Some("D:\\c"));
        s.close_tab("D:\\c").unwrap();
        assert_eq!(
            s.active.as_deref(),
            Some("D:\\b"),
            "falls back to the neighbour"
        );
        s.close_tab("D:\\a").unwrap();
        assert_eq!(s.tabs, ["D:\\b"]);
        assert_eq!(s.recently_closed, ["D:\\a", "D:\\c"]);
        assert_eq!(s.take_reopen().as_deref(), Some("D:\\a"));
        s.open_tab("D:\\a").unwrap();
        assert_eq!(s.recently_closed, ["D:\\c"]);
        assert!(s.close_tab("D:\\nope").is_err());
    }

    #[test]
    fn same_folder_twice_is_refused_in_any_spelling() {
        let mut s = AppState::default();
        s.open_tab("D:\\Proj\\x").unwrap();
        assert!(s.open_tab("D:\\Proj\\x\\").is_err());
        if cfg!(windows) {
            assert!(s.open_tab("d:/proj/X").is_err());
            assert!(s.open_tab("\\\\?\\D:\\Proj\\x").is_err());
        }
    }

    #[test]
    fn limit_and_reorder() {
        let mut s = AppState {
            max_tabs: 3,
            ..Default::default()
        };
        for f in ["a", "b", "c"] {
            s.open_tab(f).unwrap();
        }
        assert!(s.open_tab("d").is_err());
        s.move_tab(2, 0).unwrap();
        assert_eq!(s.tabs, ["c", "a", "b"]);
        assert!(s.move_tab(0, 3).is_err());
        s.set_active("a").unwrap();
        assert_eq!(s.active.as_deref(), Some("a"));
        assert!(s.set_active("zzz").is_err());
    }

    #[test]
    fn recently_closed_keeps_ten() {
        let mut s = AppState {
            max_tabs: 50,
            ..Default::default()
        };
        for i in 0..15 {
            s.open_tab(&format!("f{i}")).unwrap();
        }
        for i in 0..15 {
            s.close_tab(&format!("f{i}")).unwrap();
        }
        assert_eq!(s.recently_closed.len(), RECENTLY_CLOSED_KEEP);
        assert_eq!(s.recently_closed[0], "f14");
    }

    #[test]
    fn round_trip_keeps_other_owners_keys() {
        let d = tempdir();
        let p = d.join("AgentMonitor").join("app.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(
            &p,
            r#"{"providers":{"claude":{"command":"claude"}},"window":{"w":1200},"tabs":["x"]}"#,
        )
        .unwrap();
        let mut s = AppState::load(&p).unwrap();
        s.open_tab("y").unwrap();
        s.save(&p).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["providers"]["claude"]["command"], "claude");
        assert_eq!(v["window"]["w"], 1200);
        assert_eq!(v["tabs"], serde_json::json!(["x", "y"]));
        assert_eq!(
            AppState::load(&d.join("none.json")).unwrap(),
            AppState::default()
        );
    }

    #[test]
    fn normalize_repairs_a_hand_edited_file() {
        let mut s = AppState {
            tabs: vec!["a".into(), "A".into(), "b".into()],
            active: Some("gone".into()),
            ..Default::default()
        };
        s.normalize();
        if cfg!(windows) {
            assert_eq!(s.tabs, ["a", "b"]);
        }
        assert_eq!(s.active, s.tabs.first().cloned());
    }

    #[test]
    fn automation_keys_default_and_roundtrip() {
        // an app.json from before milestone 8 loads, with the defaults
        let old: AppState =
            serde_json::from_str(r#"{"tabs":["a"],"windowState":{"w":1}}"#).unwrap();
        assert_eq!(old.webhook_port, 4319);
        assert_eq!(old.late_grace_secs, 300);
        assert!(old.secret_names.is_empty());
        assert_eq!(old.approval_for(r"D:\x"), ApprovalSetting::Ask);
        assert_eq!(old.extra["windowState"]["w"], 1);

        let mut s = old;
        s.set_approval(r"D:\Proj\X", ApprovalSetting::None);
        s.secret_names = vec!["GITHUB_TOKEN".into()];
        s.webhook_port = 5000;
        if cfg!(windows) {
            assert_eq!(s.approval_for("d:/proj/x/"), ApprovalSetting::None);
        } else {
            assert_eq!(s.approval_for(r"D:\Proj\X"), ApprovalSetting::None);
        }
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["automationApproval"][r"D:\Proj\X"], "none");
        assert_eq!(json["webhookPort"], 5000);
        assert_eq!(json["secretNames"][0], "GITHUB_TOKEN");
        assert_eq!(json["lateGraceSecs"], 300);
        let back: AppState = serde_json::from_value(json).unwrap();
        assert_eq!(back, s);
        // back to Ask removes the entry
        let reset_key = if cfg!(windows) {
            r"D:\proj\x"
        } else {
            r"D:\Proj\X"
        };
        s.set_approval(reset_key, ApprovalSetting::Ask);
        assert!(s.automation_approval.is_empty());
    }

    #[test]
    fn queue_continue_on_failure_defaults_false_and_roundtrips() {
        let old: AppState = serde_json::from_str(r#"{"tabs":["a"]}"#).unwrap();
        assert!(!old.queue_continue_on_failure);

        let mut s = old;
        s.queue_continue_on_failure = true;
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["queueContinueOnFailure"], true);
        let back: AppState = serde_json::from_value(json).unwrap();
        assert!(back.queue_continue_on_failure);
    }

    #[test]
    fn default_max_tabs_is_20_and_upgrades_legacy_8_on_load() {
        let mut s = AppState::default();
        assert_eq!(s.max_tabs, 20);
        for i in 0..20 {
            s.open_tab(&format!("D:\\proj-{i}")).unwrap();
        }
        assert!(s.open_tab("D:\\proj-20").is_err());

        let d = tempdir();
        let p = d.join("app.json");
        std::fs::write(&p, r#"{"tabs":["D:\\a"],"max_tabs":8}"#).unwrap();
        let loaded = AppState::load(&p).unwrap();
        assert_eq!(loaded.max_tabs, DEFAULT_MAX_TABS);

        let p_custom = d.join("app_custom.json");
        std::fs::write(&p_custom, r#"{"tabs":["D:\\a"],"max_tabs":5}"#).unwrap();
        let loaded_custom = AppState::load(&p_custom).unwrap();
        assert_eq!(loaded_custom.max_tabs, 5);
    }

    #[test]
    fn workflow_flag_dismissed_defaults_empty_and_roundtrips() {
        let old: AppState = serde_json::from_str(r#"{"tabs":["D:\\a"]}"#).unwrap();
        assert!(old.workflow_flag_dismissed.is_empty());
        assert!(!old.is_workflow_flag_dismissed(r"D:\a"));

        let mut s = old;
        s.set_workflow_flag_dismissed(r"D:\Proj\One", true);
        assert!(s.is_workflow_flag_dismissed(r"D:\Proj\One"));
        if cfg!(windows) {
            assert!(s.is_workflow_flag_dismissed("d:/proj/one/"));
        }

        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(
            json["workflowFlagDismissed"],
            serde_json::json!([r"D:\Proj\One"])
        );
        let back: AppState = serde_json::from_value(json).unwrap();
        assert_eq!(back, s);

        s.set_workflow_flag_dismissed(r"D:\Proj\One\", false);
        assert!(s.workflow_flag_dismissed.is_empty());
        assert!(!s.is_workflow_flag_dismissed(r"D:\Proj\One"));
    }

    #[test]
    fn moved_windows_defaults_empty_and_roundtrips_with_same_folder() {
        // Pre-M24b app.json without `movedWindows` loads cleanly and preserves unknown keys.
        let old: AppState =
            serde_json::from_str(r#"{"tabs":["D:\\a"],"overlay":{"x":12}}"#).unwrap();
        assert!(old.moved_windows.is_empty());
        assert_eq!(old.moved_window_for(r"D:\a"), None);
        assert_eq!(old.extra["overlay"]["x"], 12);

        let d = tempdir();
        let p = d.join("app.json");
        let mut s = old;
        let place1 = MovedWinPlace {
            w: 1040.0,
            h: 760.0,
            x: Some(120.0),
            y: Some(80.0),
            maximized: false,
        };
        s.set_moved_window(r"D:\Proj\One", place1);
        assert_eq!(s.moved_window_for(r"D:\Proj\One"), Some(place1));
        assert_eq!(s.moved_window_for(r"\\?\D:\Proj\One\"), Some(place1));
        assert_eq!(s.moved_window_for("D:/Proj/One/"), Some(place1));
        if cfg!(windows) {
            assert_eq!(s.moved_window_for("d:/proj/one/"), Some(place1));
            assert_eq!(s.moved_window_for(r"\\?\d:\proj\ONE"), Some(place1));
        }

        // Updating with another spelling replaces the existing key instead of duplicating it.
        let place2 = MovedWinPlace {
            w: 900.0,
            h: 640.0,
            x: None,
            y: None,
            maximized: true,
        };
        let update_key = if cfg!(windows) {
            r"\\?\d:\proj\one\"
        } else {
            "D:/Proj/One/"
        };
        s.set_moved_window(update_key, place2);
        assert_eq!(s.moved_windows.len(), 1);
        assert_eq!(s.moved_window_for(r"D:\Proj\One"), Some(place2));

        s.save(&p).unwrap();
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(raw["overlay"]["x"], 12);
        assert_eq!(raw["movedWindows"][update_key]["w"], 900.0);
        assert_eq!(raw["movedWindows"][update_key]["h"], 640.0);
        assert_eq!(raw["movedWindows"][update_key]["maximized"], true);
        assert!(raw["movedWindows"][update_key].get("x").is_none());
        assert!(raw["movedWindows"][update_key].get("y").is_none());

        let loaded = AppState::load(&p).unwrap();
        assert_eq!(loaded, s);

        let mut removed = loaded;
        removed.remove_moved_window("D:/Proj/One");
        assert!(removed.moved_windows.is_empty());
        assert_eq!(removed.moved_window_for(r"D:\Proj\One"), None);
    }

    #[test]
    fn sleep_background_tabs_on_start_defaults_true_and_roundtrips() {
        let old: AppState = serde_json::from_str(r#"{"tabs":["D:\\a"]}"#).unwrap();
        assert!(old.sleep_background_tabs_on_start);

        let mut s = old;
        s.sleep_background_tabs_on_start = false;
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["sleepBackgroundTabsOnStart"], false);
        let back: AppState = serde_json::from_value(json).unwrap();
        assert!(!back.sleep_background_tabs_on_start);
    }
}
