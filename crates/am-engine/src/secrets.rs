//! Secrets (milestone 8, plan-m8.md section 1.7): values in Windows Credential Manager behind the
//! [`SecretStore`] trait, the name list in `app.json`, log masking, the warning list and the
//! helper mode `agent-monitor secret list` / `secret run NAME[,NAME2] -- <command> [args]`.
//!
//! A value is never written to a file by this module, never printed, and never part of an error.

use am_core::appstate::{self, AppState};
use am_core::eventlog::{register_mask, unregister_mask};
use am_core::secretname;
use am_core::FloorLayout;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Where secret values live. Account names are `secret/<NAME>` and `webhook/<webhook id>`.
pub trait SecretStore: Send + Sync {
    fn get(&self, account: &str) -> Result<Option<String>, String>;
    fn set(&self, account: &str, value: &str) -> Result<(), String>;
    /// Deleting an account that is not there is not an error.
    fn delete(&self, account: &str) -> Result<(), String>;
}

pub use crate::secrets_file::FileSecretStore;

/// The platform store: Windows Credential Manager on Windows, an encrypted file elsewhere (M20).
pub fn default_store() -> Arc<dyn SecretStore> {
    #[cfg(windows)]
    {
        Arc::new(KeyringStore)
    }
    #[cfg(not(windows))]
    {
        Arc::new(FileSecretStore::default_location())
    }
}

/// Windows Credential Manager through the `keyring` crate (service `AgentMonitor`).
#[cfg(windows)]
#[derive(Default)]
pub struct KeyringStore;

#[cfg(windows)]
fn entry(account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(secretname::KEYRING_SERVICE, account)
        .map_err(|e| format!("credential store: {e}"))
}

#[cfg(windows)]
impl SecretStore for KeyringStore {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        match entry(account)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("credential store: {e}")),
        }
    }
    fn set(&self, account: &str, value: &str) -> Result<(), String> {
        entry(account)?
            .set_password(value)
            .map_err(|e| format!("credential store: {e}"))
    }
    fn delete(&self, account: &str) -> Result<(), String> {
        match entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("credential store: {e}")),
        }
    }
}

/// An in-memory store for tests (and shared between a "helper" and the "app" in a test).
#[derive(Default, Clone)]
pub struct MemoryStore {
    map: Arc<Mutex<BTreeMap<String, String>>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        Ok(self.map.lock().unwrap().get(account).cloned())
    }
    fn set(&self, account: &str, value: &str) -> Result<(), String> {
        self.map
            .lock()
            .unwrap()
            .insert(account.into(), value.into());
        Ok(())
    }
    fn delete(&self, account: &str) -> Result<(), String> {
        self.map.lock().unwrap().remove(account);
        Ok(())
    }
}

/// What the Connections screen shows about the secrets: names and warnings, never values.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretsView {
    pub secrets: Vec<SecretInfo>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretInfo {
    pub name: String,
    /// Set when the name is on the API-key list (plan 1.7).
    pub warning: Option<String>,
}

/// The secret manager of the app (machine wide, owned by the engine).
pub struct Secrets {
    store: Arc<dyn SecretStore>,
    app_json: PathBuf,
}

impl Secrets {
    pub fn new(store: Arc<dyn SecretStore>, app_json: PathBuf) -> Self {
        Self { store, app_json }
    }

    pub fn store(&self) -> Arc<dyn SecretStore> {
        self.store.clone()
    }

    fn load(&self) -> Result<AppState, String> {
        AppState::load(&self.app_json).map_err(|e| e.to_string())
    }

    pub fn names(&self) -> Vec<String> {
        self.load().map(|s| s.secret_names).unwrap_or_default()
    }

    pub fn view(&self) -> SecretsView {
        SecretsView {
            secrets: self
                .names()
                .into_iter()
                .map(|name| SecretInfo {
                    warning: secretname::api_key_warning(&name),
                    name,
                })
                .collect(),
        }
    }

    /// Register every saved value with the log mask. Run at app start. A value that cannot be read
    /// is skipped (its name stays listed).
    pub fn register_all(&self) {
        for n in self.names() {
            if let Ok(Some(v)) = self.store.get(&secretname::account(&n)) {
                register_mask(&v);
            }
        }
    }

    /// Register every webhook secret of a loaded store with the log mask (M8-2). Run when a
    /// floor opens, with the ids of its webhooks.
    pub fn register_webhooks<'a>(&self, ids: impl IntoIterator<Item = &'a str>) {
        for id in ids {
            if let Ok(Some(v)) = self.store.get(&secretname::webhook_account(id)) {
                register_mask(&v);
            }
        }
    }

    /// Save or replace a secret. Returns the warning for an API-key name, if any. The old value
    /// is unmasked and the new one masked at once.
    pub fn save(&self, name: &str, value: &str) -> Result<Option<String>, String> {
        secretname::validate_name(name).map_err(|e| e.to_string())?;
        secretname::validate_value(value).map_err(|e| e.to_string())?;
        let account = secretname::account(name);
        let old = self.store.get(&account)?;
        self.store.set(&account, value)?;
        if let Some(o) = old {
            if o != value {
                unregister_mask(&o);
            }
        }
        register_mask(value);
        {
            // S11: load, change and save under the app.json lock (the UI thread writes it too).
            let _app_json = am_core::appstate::lock_app_json();
            let mut st = self.load()?;
            if !st.secret_names.iter().any(|n| n == name) {
                st.secret_names.push(name.to_owned());
                st.secret_names.sort();
                st.save(&self.app_json).map_err(|e| e.to_string())?;
            }
        }
        Ok(secretname::api_key_warning(name))
    }

    /// Delete a secret: the value, its mask and its name.
    pub fn delete(&self, name: &str) -> Result<(), String> {
        let account = secretname::account(name);
        if let Some(v) = self.store.get(&account)? {
            unregister_mask(&v);
        }
        self.store.delete(&account)?;
        // S11: load, change and save under the app.json lock (the UI thread writes it too).
        let _app_json = am_core::appstate::lock_app_json();
        let mut st = self.load()?;
        let n = st.secret_names.len();
        st.secret_names.retain(|x| x != name);
        if st.secret_names.len() != n {
            st.save(&self.app_json).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// A webhook's secret (plan 1.6): made, read and removed here so the masking is in one place.
    pub fn set_webhook_secret(&self, webhook_id: &str, value: &str) -> Result<(), String> {
        let account = secretname::webhook_account(webhook_id);
        if let Some(old) = self.store.get(&account)? {
            unregister_mask(&old);
        }
        self.store.set(&account, value)?;
        register_mask(value);
        Ok(())
    }

    pub fn webhook_secret(&self, webhook_id: &str) -> Result<Option<String>, String> {
        self.store.get(&secretname::webhook_account(webhook_id))
    }

    pub fn delete_webhook_secret(&self, webhook_id: &str) -> Result<(), String> {
        let account = secretname::webhook_account(webhook_id);
        if let Some(old) = self.store.get(&account)? {
            unregister_mask(&old);
        }
        self.store.delete(&account)
    }
}

// ------------------------------------------------------------------------------------ helper

/// Entry point of `agent-monitor secret ...`. Returns the process exit code.
pub fn run_helper(args: &[String]) -> i32 {
    let mut out = std::io::stdout();
    let mut err = std::io::stderr();
    run_helper_with(
        default_store().as_ref(),
        &appstate::default_path(),
        args,
        std::env::var_os("AGENT_DIR").map(PathBuf::from).as_deref(),
        &mut out,
        &mut err,
    )
}

const USAGE: &str =
    "usage: agent-monitor secret list | agent-monitor secret run NAME[,NAME2] -- <command> [args]";

/// The helper with its inputs passed in, so tests run it without a terminal or Credential Manager.
pub fn run_helper_with(
    store: &dyn SecretStore,
    app_json: &Path,
    args: &[String],
    agent_dir: Option<&Path>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    match args.first().map(String::as_str) {
        Some("list") => {
            let names = AppState::load(app_json)
                .map(|s| s.secret_names)
                .unwrap_or_default();
            for n in names
                .into_iter()
                .filter(|n| secretname::validate_name(n).is_ok())
            {
                // harmless: stderr or the lock file cannot be written; nothing else to tell
                let _ = writeln!(out, "{n}");
            }
            0
        }
        Some("run") => run_command(store, app_json, &args[1..], agent_dir, err),
        _ => {
            // harmless: stderr or the lock file cannot be written; nothing else to tell
            let _ = writeln!(err, "{USAGE}");
            2
        }
    }
}

fn run_command(
    store: &dyn SecretStore,
    app_json: &Path,
    args: &[String],
    agent_dir: Option<&Path>,
    err: &mut dyn Write,
) -> i32 {
    let Some(sep) = args.iter().position(|a| a == "--") else {
        // harmless: stderr or the lock file cannot be written; nothing else to tell
        let _ = writeln!(err, "{USAGE}");
        return 2;
    };
    let (names_arg, cmd) = (&args[..sep], &args[sep + 1..]);
    if names_arg.len() != 1 || cmd.is_empty() {
        // harmless: stderr or the lock file cannot be written; nothing else to tell
        let _ = writeln!(err, "{USAGE}");
        return 2;
    }
    let names: Vec<&str> = names_arg[0].split(',').filter(|n| !n.is_empty()).collect();
    if names.is_empty() {
        // harmless: stderr or the lock file cannot be written; nothing else to tell
        let _ = writeln!(err, "{USAGE}");
        return 2;
    }
    let known = AppState::load(app_json)
        .map(|s| s.secret_names)
        .unwrap_or_default();
    // Look every value up before starting anything: one unknown name starts nothing.
    let mut env: Vec<(String, String)> = vec![];
    for n in &names {
        if secretname::validate_name(n).is_err() || !known.iter().any(|k| k == n) {
            // harmless: stderr or the lock file cannot be written; nothing else to tell
            let _ = writeln!(err, "agent-monitor secret: no secret named {n}");
            return 3;
        }
        match store.get(&secretname::account(n)) {
            Ok(Some(v)) => env.push(((*n).to_owned(), v)),
            Ok(None) => {
                // harmless: stderr or the lock file cannot be written; nothing else to tell
                let _ = writeln!(err, "agent-monitor secret: no secret named {n}");
                return 3;
            }
            Err(_) => {
                // harmless: stderr or the lock file cannot be written; nothing else to tell
                let _ = writeln!(
                    err,
                    "agent-monitor secret: cannot read {n} from the credential store"
                );
                return 4;
            }
        }
    }
    if let Some(dir) = agent_dir {
        let program = Path::new(&cmd[0])
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| cmd[0].clone());
        crate::applog::warn_err(
            "secrets.store",
            "record the use of a secret",
            record_use(dir, &names, &program),
        );
    }
    let mut c = std::process::Command::new(&cmd[0]);
    c.args(&cmd[1..]);
    for (k, v) in &env {
        c.env(k, v);
    }
    match c.status() {
        Ok(st) => st.code().unwrap_or(1),
        Err(e) => {
            // The error text comes from the OS about the program, never about a value.
            // harmless: stderr or the lock file cannot be written; nothing else to tell
            let _ = writeln!(
                err,
                "agent-monitor secret: cannot start {}: {}",
                cmd[0],
                e.kind()
            );
            127
        }
    }
}

/// Telemetry line of a use (name and program name; no arguments, no value).
pub const USE_EVENT: &str = "secret-use";

fn record_use(agent_dir: &Path, names: &[&str], program: &str) -> std::io::Result<()> {
    let line = serde_json::json!({
        "ev": USE_EVENT,
        "t": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "payload": { "names": names, "program": program },
    })
    .to_string();
    let dir = agent_dir.join(".telemetry");
    std::fs::create_dir_all(&dir)?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("events.jsonl"))?;
    f.write_all(format!("{line}\n").as_bytes())
}

/// One use of secrets seen in an agent's telemetry.
#[derive(Debug, Clone, PartialEq)]
pub struct SecretUse {
    pub agent: String,
    pub names: Vec<String>,
    pub program: String,
}

/// Reads new `secret-use` lines from the agents' telemetry files, with its own file offsets (the
/// runtime reads the same files for its own events).
#[derive(Default)]
pub struct UseScanner {
    offsets: BTreeMap<String, u64>,
    primed: bool,
}

impl UseScanner {
    /// New uses since the last call. The first call only records where the files end, so a
    /// restart does not log old uses again.
    pub fn scan(&mut self, layout: &FloorLayout, agents: &[String]) -> Vec<SecretUse> {
        let mut found = vec![];
        for a in agents {
            let path = layout.agent(a).telemetry_events();
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            let off =
                self.offsets
                    .entry(a.clone())
                    .or_insert(if self.primed { 0 } else { meta.len() });
            if meta.len() < *off {
                *off = 0;
            }
            for line in crate::floor::read_new_lines(&path, off) {
                if let Some(u) = parse_use(a, &line) {
                    found.push(u);
                }
            }
        }
        self.primed = true;
        found
    }
}

fn parse_use(agent: &str, line: &str) -> Option<SecretUse> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    if v.get("ev")?.as_str()? != USE_EVENT {
        return None;
    }
    let p = v.get("payload")?;
    Some(SecretUse {
        agent: agent.to_owned(),
        names: p
            .get("names")?
            .as_array()?
            .iter()
            .filter_map(|n| n.as_str().map(str::to_owned))
            .collect(),
        program: p.get("program")?.as_str()?.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use am_core::eventlog::{self, EventKind, LogEvent};

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("am-secrets-{tag}-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn setup(tag: &str) -> (Secrets, MemoryStore, PathBuf) {
        let d = tmp(tag);
        let store = MemoryStore::new();
        let s = Secrets::new(Arc::new(store.clone()), d.join("app.json"));
        (s, store, d)
    }

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    /// A shell command line that exits with `code` after printing `text`.
    fn shell(text_cmd: &str, code: i32) -> Vec<String> {
        if cfg!(windows) {
            args(&["cmd", "/c", &format!("{text_cmd} & exit {code}")])
        } else {
            args(&["sh", "-c", &format!("{text_cmd}; exit {code}")])
        }
    }
    fn echo_var(name: &str) -> String {
        if cfg!(windows) {
            format!("echo %{name}%")
        } else {
            format!("echo ${name}")
        }
    }

    #[test]
    fn save_list_replace_delete() {
        let (s, store, d) = setup("crud");
        assert!(
            s.save("GITHUB_TOKEN", "short").is_err(),
            "under 8 characters"
        );
        assert!(s.save("github", "longenough1").is_err(), "bad name");
        assert_eq!(s.save("GITHUB_TOKEN", "value-one-123").unwrap(), None);
        s.save("ZED", "zed-value-456").unwrap();
        assert_eq!(s.names(), ["GITHUB_TOKEN", "ZED"]);
        s.save("GITHUB_TOKEN", "value-two-123").unwrap();
        assert_eq!(s.names().len(), 2, "replace does not add a second name");
        assert_eq!(
            store.get("secret/GITHUB_TOKEN").unwrap().as_deref(),
            Some("value-two-123")
        );
        // the value is in the store only: not in app.json
        let app = std::fs::read_to_string(d.join("app.json")).unwrap();
        assert!(
            app.contains("GITHUB_TOKEN") && !app.contains("value-two-123"),
            "{app}"
        );
        s.delete("GITHUB_TOKEN").unwrap();
        assert_eq!(s.names(), ["ZED"]);
        assert!(store.get("secret/GITHUB_TOKEN").unwrap().is_none());
        s.delete("GITHUB_TOKEN").unwrap();
    }

    #[test]
    fn api_key_name_warns_but_saves() {
        let (s, _st, _d) = setup("warn");
        let w = s.save("ANTHROPIC_API_KEY", "sk-test-value-1").unwrap();
        assert!(w.unwrap().contains("subscription"));
        let v = s.view();
        assert!(v.secrets[0].warning.is_some());
    }

    #[test]
    fn values_are_masked_in_the_log_and_unmasked_on_delete() {
        let (s, _st, d) = setup("mask");
        let layout = FloorLayout::new(d.join("proj"));
        s.save("MASK_ME", "mask-value-AAAA1111").unwrap();
        let ev = LogEvent::new(
            EventKind::Message,
            Some("a"),
            serde_json::json!({"subject": "x mask-value-AAAA1111 y"}),
        );
        eventlog::append(&layout, &ev).unwrap();
        let raw = std::fs::read_to_string(layout.log()).unwrap();
        assert!(
            !raw.contains("mask-value-AAAA1111") && raw.contains("x *** y"),
            "{raw}"
        );
        // replacing masks the new value and releases the old one
        s.save("MASK_ME", "mask-value-BBBB2222").unwrap();
        eventlog::append(
            &layout,
            &LogEvent::new(
                EventKind::Message,
                None,
                serde_json::json!({"s":"mask-value-AAAA1111 mask-value-BBBB2222"}),
            ),
        )
        .unwrap();
        let raw = std::fs::read_to_string(layout.log()).unwrap();
        let last = raw.lines().last().unwrap();
        assert!(
            last.contains("mask-value-AAAA1111") && !last.contains("mask-value-BBBB2222"),
            "{last}"
        );
        s.delete("MASK_ME").unwrap();
        eventlog::append(
            &layout,
            &LogEvent::new(
                EventKind::Message,
                None,
                serde_json::json!({"s":"mask-value-BBBB2222"}),
            ),
        )
        .unwrap();
        assert!(std::fs::read_to_string(layout.log())
            .unwrap()
            .lines()
            .last()
            .unwrap()
            .contains("mask-value-BBBB2222"));
        eventlog::unregister_mask("mask-value-AAAA1111");
    }

    #[test]
    fn register_all_masks_saved_values_at_start() {
        let (s, store, d) = setup("regall");
        store.set("secret/BOOT_ONE", "boot-value-ZZZZ9999").unwrap();
        let st = AppState {
            secret_names: vec!["BOOT_ONE".into()],
            ..AppState::default()
        };
        st.save(&d.join("app.json")).unwrap();
        s.register_all();
        let layout = FloorLayout::new(d.join("proj"));
        eventlog::append(
            &layout,
            &LogEvent::new(
                EventKind::Message,
                None,
                serde_json::json!({"s":"boot-value-ZZZZ9999"}),
            ),
        )
        .unwrap();
        assert!(!std::fs::read_to_string(layout.log())
            .unwrap()
            .contains("boot-value-ZZZZ9999"));
        eventlog::unregister_mask("boot-value-ZZZZ9999");
    }

    #[test]
    fn webhook_secret_roundtrip_and_mask() {
        let (s, _st, d) = setup("wh");
        s.set_webhook_secret("wh_1", "hook-secret-QQQQ7777")
            .unwrap();
        assert_eq!(
            s.webhook_secret("wh_1").unwrap().as_deref(),
            Some("hook-secret-QQQQ7777")
        );
        let layout = FloorLayout::new(d.join("proj"));
        eventlog::append(
            &layout,
            &LogEvent::new(
                EventKind::Webhook,
                None,
                serde_json::json!({"s":"hook-secret-QQQQ7777"}),
            ),
        )
        .unwrap();
        assert!(!std::fs::read_to_string(layout.log())
            .unwrap()
            .contains("hook-secret-QQQQ7777"));
        s.delete_webhook_secret("wh_1").unwrap();
        assert!(s.webhook_secret("wh_1").unwrap().is_none());
        assert!(
            s.names().is_empty(),
            "webhook secrets are not in the name list"
        );
    }

    #[test]
    fn helper_list_prints_names_only() {
        let (s, store, d) = setup("list");
        s.save("AAA_KEY", "secret-value-1").unwrap();
        s.save("BBB_KEY", "secret-value-2").unwrap();
        let (mut out, mut err) = (vec![], vec![]);
        let code = run_helper_with(
            &store,
            &d.join("app.json"),
            &args(&["list"]),
            None,
            &mut out,
            &mut err,
        );
        assert_eq!(code, 0);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text, "AAA_KEY\nBBB_KEY\n");
        assert!(!text.contains("secret-value"));
    }

    #[test]
    fn helper_run_sets_the_variable_for_the_child_and_passes_the_exit_code() {
        let (s, store, d) = setup("run");
        s.save("CHILD_TOKEN", "child-value-123").unwrap();
        std::env::remove_var("CHILD_TOKEN");
        let mut a = args(&["run", "CHILD_TOKEN", "--"]);
        a.extend(shell("echo hi", 7)); // the child exits 7
        let (mut out, mut err) = (vec![], vec![]);
        let code = run_helper_with(&store, &d.join("app.json"), &a, None, &mut out, &mut err);
        assert_eq!(code, 7, "exit code passes through");
        assert!(err.is_empty());
        // the variable is not in the helper's own environment before or after
        assert!(std::env::var("CHILD_TOKEN").is_err());
        // the child saw it: have it write the value to a file
        let file = d.join("seen.txt");
        let cmd = if cfg!(windows) {
            format!("echo %CHILD_TOKEN%> {}", file.display())
        } else {
            format!("echo $CHILD_TOKEN > {}", file.display())
        };
        let mut a = args(&["run", "CHILD_TOKEN", "--"]);
        a.extend(shell(&cmd, 0));
        assert_eq!(
            run_helper_with(&store, &d.join("app.json"), &a, None, &mut out, &mut err),
            0
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap().trim(),
            "child-value-123"
        );
        assert!(std::env::var("CHILD_TOKEN").is_err());
        // harmless: test code
        let _ = echo_var("X");
    }

    #[test]
    fn helper_two_names_and_unknown_name_starts_nothing() {
        let (s, store, d) = setup("two");
        s.save("ONE_NAME", "one-value-1234").unwrap();
        s.save("TWO_NAME", "two-value-1234").unwrap();
        let marker = d.join("started.txt");
        let touch = if cfg!(windows) {
            format!("echo x> {}", marker.display())
        } else {
            format!("echo x > {}", marker.display())
        };
        let mut a = args(&["run", "ONE_NAME,MISSING_NAME", "--"]);
        a.extend(shell(&touch, 0));
        let (mut out, mut err) = (vec![], vec![]);
        let code = run_helper_with(&store, &d.join("app.json"), &a, None, &mut out, &mut err);
        assert_ne!(code, 0);
        assert!(!marker.exists(), "the command must not start");
        let e = String::from_utf8(err).unwrap();
        assert!(
            e.contains("MISSING_NAME") && !e.contains("one-value-1234"),
            "{e}"
        );
        // both known: both are set
        let both = if cfg!(windows) {
            format!("echo %ONE_NAME%/%TWO_NAME%> {}", marker.display())
        } else {
            format!("echo $ONE_NAME/$TWO_NAME > {}", marker.display())
        };
        let mut a = args(&["run", "ONE_NAME,TWO_NAME", "--"]);
        a.extend(shell(&both, 0));
        let (mut out, mut err) = (vec![], vec![]);
        assert_eq!(
            run_helper_with(&store, &d.join("app.json"), &a, None, &mut out, &mut err),
            0
        );
        assert_eq!(
            std::fs::read_to_string(&marker).unwrap().trim(),
            "one-value-1234/two-value-1234"
        );
    }

    #[test]
    fn helper_usage_errors_and_a_missing_program_hold_no_value() {
        let (s, store, d) = setup("usage");
        s.save("USE_NAME", "use-value-12345").unwrap();
        for bad in [
            vec![],
            args(&["run"]),
            args(&["run", "USE_NAME"]),
            args(&["run", "USE_NAME", "--"]),
            args(&["nope"]),
        ] {
            let (mut out, mut err) = (vec![], vec![]);
            assert_eq!(
                run_helper_with(&store, &d.join("app.json"), &bad, None, &mut out, &mut err),
                2,
                "{bad:?}"
            );
        }
        let (mut out, mut err) = (vec![], vec![]);
        let code = run_helper_with(
            &store,
            &d.join("app.json"),
            &args(&["run", "USE_NAME", "--", "no-such-program-zzz"]),
            None,
            &mut out,
            &mut err,
        );
        assert_eq!(code, 127);
        assert!(!String::from_utf8(err).unwrap().contains("use-value-12345"));
    }

    #[test]
    fn a_use_is_recorded_once_with_name_and_program_only() {
        let (s, store, d) = setup("use");
        s.save("USE_NAME", "use-value-98765").unwrap();
        let layout = FloorLayout::new(d.join("proj"));
        let agent_dir = layout.agent("worker").dir().to_path_buf();
        std::fs::create_dir_all(&agent_dir).unwrap();
        let mut scan = UseScanner::default();
        assert!(scan.scan(&layout, &["worker".into()]).is_empty());
        let mut a = args(&["run", "USE_NAME", "--"]);
        a.extend(shell("echo hi", 0));
        let (mut out, mut err) = (vec![], vec![]);
        run_helper_with(
            &store,
            &d.join("app.json"),
            &a,
            Some(&agent_dir),
            &mut out,
            &mut err,
        );
        let uses = scan.scan(&layout, &["worker".into()]);
        assert_eq!(uses.len(), 1);
        assert_eq!(uses[0].agent, "worker");
        assert_eq!(uses[0].names, ["USE_NAME"]);
        assert!(
            uses[0]
                .program
                .starts_with(if cfg!(windows) { "cmd" } else { "sh" }),
            "{}",
            uses[0].program
        );
        let raw = std::fs::read_to_string(layout.agent("worker").telemetry_events()).unwrap();
        assert!(
            !raw.contains("use-value-98765") && !raw.contains("echo"),
            "{raw}"
        );
        assert!(
            scan.scan(&layout, &["worker".into()]).is_empty(),
            "read once"
        );
    }

    #[test]
    fn a_secret_saved_while_an_agent_runs_is_usable_at_once() {
        // The helper reads the store on every run: no restart, nothing cached.
        let (s, store, d) = setup("live");
        let (mut out, mut err) = (vec![], vec![]);
        let a0 = {
            let mut a = args(&["run", "LATE_NAME", "--"]);
            a.extend(shell("echo hi", 0));
            a
        };
        assert_eq!(
            run_helper_with(&store, &d.join("app.json"), &a0, None, &mut out, &mut err),
            3
        );
        s.save("LATE_NAME", "late-value-1234").unwrap();
        assert_eq!(
            run_helper_with(&store, &d.join("app.json"), &a0, None, &mut out, &mut err),
            0
        );
    }

    #[test]
    fn s4_helper_never_lists_or_exposes_forged_bot_credentials() {
        let (s, store, d) = setup("bot-guard");
        s.save("VALID_KEY", "valid-secret-1234").unwrap();
        store
            .set("bot/Telegram/123/token", "tg-bot-token-secret")
            .unwrap();
        store
            .set("bot/Slack/456/app", "xapp-slack-app-secret")
            .unwrap();

        let app_json = d.join("app.json");
        let mut state = AppState::load(&app_json).unwrap();
        state.secret_names.push("bot/Telegram/123/token".into());
        state.secret_names.push("bot/Slack/456/app".into());
        state.save(&app_json).unwrap();

        let (mut out, mut err) = (vec![], vec![]);
        assert_eq!(
            run_helper_with(
                &store,
                &app_json,
                &args(&["list"]),
                None,
                &mut out,
                &mut err
            ),
            0
        );
        let listed = String::from_utf8(out).unwrap();
        assert!(listed.contains("VALID_KEY"), "{listed}");
        assert!(!listed.contains("bot/"), "{listed}");

        for forged in [
            "bot/Telegram/123/token",
            "VALID_KEY,bot/Telegram/123/token",
            "bot/Slack/456/app,VALID_KEY",
        ] {
            let (mut out, mut err) = (vec![], vec![]);
            let mut a = args(&["run", forged, "--"]);
            a.extend(shell("echo %VALID_KEY%", 0));
            let code = run_helper_with(&store, &app_json, &a, None, &mut out, &mut err);
            assert_eq!(code, 3, "forged={forged}");
            let err_s = String::from_utf8(err).unwrap();
            assert!(!err_s.contains("tg-bot-token-secret"), "{err_s}");
            assert!(!err_s.contains("xapp-slack-app-secret"), "{err_s}");
            assert!(!err_s.contains("valid-secret-1234"), "{err_s}");
        }
    }
}
