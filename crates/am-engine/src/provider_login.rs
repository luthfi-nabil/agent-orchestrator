//! Login check per provider (M2-B11, F15.1 and "not logged in" row state).
//!
//! Run before the first start of an agent and from the "test login" button. The result is cached
//! for 10 minutes per provider. A provider that cannot be checked reports `Unknown`, which does
//! not block a start.

use crate::provider::resolve_program;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const CACHE_TTL: Duration = Duration::from_secs(600);
const CHECK_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginState {
    LoggedIn,
    /// The CLI says there is no usable login. The text is shown on the row.
    NotLoggedIn(String),
    /// Could not decide (CLI missing, timeout, unknown output). Does not block a start.
    Unknown(String),
    /// Nothing to check (custom command).
    NotRequired,
}

impl LoginState {
    /// A start is blocked only by a definite "not logged in".
    pub fn blocks_start(&self) -> bool {
        matches!(self, LoginState::NotLoggedIn(_))
    }
}

/// How a provider's login is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginSpec {
    None,
    /// Run `<command> <args>`: exit 0 means logged in.
    ExitZero(&'static [&'static str]),
    /// Run it and read JSON `{"loggedIn": bool}` (Claude Code).
    JsonLoggedIn(&'static [&'static str]),
    /// Run it: logged in when the output contains the text.
    OutputContains(&'static [&'static str], &'static str),
    /// A credentials file under the user's home folder (relative path). A present file does not
    /// prove the login is accepted, so the screen marker (`LoginRequired`) still applies.
    HomeFile(&'static str),
}

/// What running a command gave back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutput {
    pub code: i32,
    pub text: String,
}

/// Runs the check command. Replaced in tests.
pub trait Runner: Send + Sync {
    /// `command` is the provider's launch word(s) (may include flags); `args` are appended.
    fn run(&self, command: &str, args: &[&str], timeout: Duration) -> Option<RunOutput>;
    fn home_file_exists(&self, rel: &str) -> bool;
}

/// Runs real processes (no PTY needed: these are non-interactive subcommands).
pub struct SystemRunner;

impl Runner for SystemRunner {
    fn run(&self, command: &str, args: &[&str], timeout: Duration) -> Option<RunOutput> {
        let mut parts = crate::provider::split_command(command);
        if parts.is_empty() {
            return None;
        }
        let (program, mut pre) = resolve_program(&parts.remove(0)).ok()?;
        pre.extend(parts);
        let mut cmd = std::process::Command::new(program);
        cmd.args(pre)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        crate::provider::strip_provider_env(&mut cmd);
        crate::hide_console(&mut cmd);
        // The login check runs in a Job Object with bounded pipe reads (M9-2, M2-R6): a `.cmd`
        // shim's grandchild that keeps the pipe open cannot hang the check or outlive a kill.
        let out = run_captured(cmd, timeout).ok()?;
        if out.timed_out {
            return None;
        }
        let mut text = out.stdout;
        text.push_str(&out.stderr);
        Some(RunOutput {
            code: out.code,
            text,
        })
    }

    fn home_file_exists(&self, rel: &str) -> bool {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
        home.map(|h| std::path::Path::new(&h).join(rel).is_file())
            .unwrap_or(false)
    }
}

use am_core::limits::looks_signed_out;

/// What a check that did not succeed shows and saves: a fixed category, never a word of the CLI's
/// own output, which may carry a credential anywhere in it (review v0.2.1 M4).
fn first_line(s: &str) -> String {
    am_core::limits::sanitize_diag(s)
}

/// Evaluate a [`LoginSpec`] with the provider's launch `command`.
pub fn check_spec(spec: LoginSpec, command: &str, runner: &dyn Runner) -> LoginState {
    match spec {
        LoginSpec::None => LoginState::NotRequired,
        LoginSpec::HomeFile(rel) => {
            if runner.home_file_exists(rel) {
                LoginState::LoggedIn
            } else {
                LoginState::NotLoggedIn(format!("no credentials file (~/{rel})"))
            }
        }
        LoginSpec::ExitZero(args) => match runner.run(command, args, CHECK_TIMEOUT) {
            None => LoginState::Unknown(format!("could not run `{command} {}`", args.join(" "))),
            Some(o) if o.code == 0 && !looks_signed_out(&o.text) => LoginState::LoggedIn,
            Some(o) => LoginState::NotLoggedIn(first_line(&o.text)),
        },
        LoginSpec::OutputContains(args, needle) => match runner.run(command, args, CHECK_TIMEOUT) {
            None => LoginState::Unknown(format!("could not run `{command} {}`", args.join(" "))),
            Some(o)
                if !looks_signed_out(&o.text)
                    && o.text
                        .to_ascii_lowercase()
                        .contains(&needle.to_ascii_lowercase()) =>
            {
                LoginState::LoggedIn
            }
            Some(o) => LoginState::NotLoggedIn(first_line(&o.text)),
        },
        LoginSpec::JsonLoggedIn(args) => match runner.run(command, args, CHECK_TIMEOUT) {
            None => LoginState::Unknown(format!("could not run `{command} {}`", args.join(" "))),
            Some(o) => {
                // The JSON object may be preceded by log lines: parse from the first brace.
                let json = o.text.find('{').map(|i| &o.text[i..]);
                let parsed = json.and_then(|j| serde_json::from_str::<serde_json::Value>(j).ok());
                match parsed.and_then(|v| v.get("loggedIn").and_then(|b| b.as_bool())) {
                    Some(true) => LoginState::LoggedIn,
                    Some(false) => LoginState::NotLoggedIn("not logged in".into()),
                    None => LoginState::Unknown(first_line(&o.text)),
                }
            }
        },
    }
}

/// Results cached for [`CACHE_TTL`], keyed by provider.
pub struct LoginCache {
    map: Mutex<HashMap<String, (Instant, LoginState)>>,
    ttl: Duration,
}

impl Default for LoginCache {
    fn default() -> Self {
        Self::with_ttl(CACHE_TTL)
    }
}

impl LoginCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// A cache that trusts a result for `ttl` (tests make it short).
    pub fn with_ttl(ttl: Duration) -> Self {
        Self {
            map: Mutex::default(),
            ttl,
        }
    }

    /// Cached result, or run `check` and store it. `force` (the "test login" button) skips the cache.
    pub fn get_or_check(
        &self,
        provider: &str,
        now: Instant,
        force: bool,
        check: impl FnOnce() -> LoginState,
    ) -> LoginState {
        let key = crate::provider_screen::canonical(provider);
        if !force {
            if let Some((at, st)) = self.map.lock().unwrap().get(&key) {
                if now.duration_since(*at) < self.ttl {
                    return st.clone();
                }
            }
        }
        let st = check();
        self.map.lock().unwrap().insert(key, (now, st.clone()));
        st
    }

    /// Cached result still inside the time limit, if any.
    pub fn peek(&self, provider: &str, now: Instant) -> Option<LoginState> {
        let key = crate::provider_screen::canonical(provider);
        let map = self.map.lock().unwrap();
        let (at, st) = map.get(&key)?;
        (now.duration_since(*at) < self.ttl).then(|| st.clone())
    }

    /// Store a result (checked off-thread).
    pub fn put(&self, provider: &str, now: Instant, state: LoginState) {
        let key = crate::provider_screen::canonical(provider);
        self.map.lock().unwrap().insert(key, (now, state));
    }

    /// Forget a provider (after the user signed in).
    pub fn invalidate(&self, provider: &str) {
        self.map
            .lock()
            .unwrap()
            .remove(&crate::provider_screen::canonical(provider));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fake {
        out: Option<RunOutput>,
        file: bool,
        runs: AtomicUsize,
    }
    impl Runner for Fake {
        fn run(&self, _c: &str, _a: &[&str], _t: Duration) -> Option<RunOutput> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            self.out.clone()
        }
        fn home_file_exists(&self, _rel: &str) -> bool {
            self.file
        }
    }
    fn fake(code: i32, text: &str) -> Fake {
        Fake {
            out: Some(RunOutput {
                code,
                text: text.into(),
            }),
            file: false,
            runs: AtomicUsize::new(0),
        }
    }

    #[test]
    fn probe_failure_never_returns_stderr_credentials() {
        let (command, args): (&str, &[&str]) = if cfg!(windows) {
            (
                "cmd",
                &["/C", "echo sentinel-secret-abc123 1>&2 & exit /b 1"],
            )
        } else {
            ("sh", &["-c", "echo sentinel-secret-abc123 >&2; exit 1"])
        };
        let error =
            run_stdout_result(command, args, std::time::Duration::from_secs(5)).unwrap_err();
        assert_eq!(error, am_core::limits::DIAG_FAILED);
    }

    #[test]
    fn exit_zero() {
        let s = LoginSpec::ExitZero(&["models"]);
        assert_eq!(
            check_spec(s, "agy", &fake(0, "m1\nm2")),
            LoginState::LoggedIn
        );
        let bad = check_spec(s, "agy", &fake(1, "\nError: please sign in\n"));
        assert_eq!(
            bad,
            LoginState::NotLoggedIn(am_core::limits::DIAG_NOT_SIGNED_IN.into())
        );
        assert!(bad.blocks_start());
        // exit 0 but text says signed out
        assert!(check_spec(s, "agy", &fake(0, "You are not logged in")).blocks_start());
    }

    #[test]
    fn json_logged_in() {
        let s = LoginSpec::JsonLoggedIn(&["auth", "status"]);
        assert_eq!(
            check_spec(
                s,
                "claude",
                &fake(
                    0,
                    "{\n \"loggedIn\": true,\n \"authMethod\": \"claude.ai\"}"
                )
            ),
            LoginState::LoggedIn
        );
        assert!(check_spec(s, "claude", &fake(1, "{\"loggedIn\": false}")).blocks_start());
        assert!(matches!(
            check_spec(s, "claude", &fake(0, "garbage")),
            LoginState::Unknown(_)
        ));
    }

    #[test]
    fn missing_cli_is_unknown_and_does_not_block() {
        let f = Fake {
            out: None,
            file: false,
            runs: AtomicUsize::new(0),
        };
        let st = check_spec(LoginSpec::ExitZero(&["models"]), "agy", &f);
        assert!(matches!(st, LoginState::Unknown(_)));
        assert!(!st.blocks_start());
    }

    #[test]
    fn home_file_and_none() {
        let mut f = fake(0, "");
        assert!(check_spec(
            LoginSpec::HomeFile(".gemini/oauth_creds.json"),
            "gemini",
            &f
        )
        .blocks_start());
        f.file = true;
        assert_eq!(
            check_spec(
                LoginSpec::HomeFile(".gemini/oauth_creds.json"),
                "gemini",
                &f
            ),
            LoginState::LoggedIn
        );
        assert_eq!(
            check_spec(LoginSpec::None, "x", &f),
            LoginState::NotRequired
        );
    }

    #[test]
    fn cache_holds_ten_minutes_and_force_bypasses() {
        let c = LoginCache::new();
        let t0 = Instant::now();
        let n = AtomicUsize::new(0);
        let run = || {
            n.fetch_add(1, Ordering::SeqCst);
            LoginState::LoggedIn
        };
        c.get_or_check("agy", t0, false, run);
        c.get_or_check("antigravity", t0 + Duration::from_secs(599), false, run);
        assert_eq!(n.load(Ordering::SeqCst), 1);
        c.get_or_check("agy", t0 + Duration::from_secs(601), false, run);
        assert_eq!(n.load(Ordering::SeqCst), 2);
        c.get_or_check("agy", t0 + Duration::from_secs(602), true, run);
        assert_eq!(n.load(Ordering::SeqCst), 3);
        c.invalidate("agy");
        c.get_or_check("agy", t0 + Duration::from_secs(603), false, run);
        assert_eq!(n.load(Ordering::SeqCst), 4);
    }
}

// ---- install and login checks for the provider settings (M7-B02) ------------------------------

/// How far a provider's install and login check got (the Providers screen shows it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallLogin {
    /// The command was not found on PATH.
    NotInstalled,
    /// Nothing to check (custom command).
    NoCheck,
    /// Installed; the login was not checked or cannot be decided.
    Unverified,
    LoggedIn,
    NotLoggedIn,
}

/// Result of [`check_install_login`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallCheck {
    pub path: Option<String>,
    pub version: Option<String>,
    pub state: InstallLogin,
    pub detail: String,
    /// The login part ran (else only the install check).
    pub login_ran: bool,
}

/// Find `exe` on PATH (PATHEXT on Windows); a path with folders is checked as given.
pub fn find_on_path(exe: &str) -> Option<std::path::PathBuf> {
    let p = std::path::Path::new(exe);
    if p.components().count() > 1 {
        return p.is_file().then(|| p.to_path_buf());
    }
    which::which(exe).ok()
}

/// What a captured child printed and how it ended.
pub(crate) struct Captured {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    /// Exit code; -1 when none (a kill, a signal).
    pub code: i32,
}

/// Run a command with no terminal and read its output with a time limit. The child and
/// everything it starts sit in a Windows Job Object (the app's own job, plus one of its own), so
/// a kill ends the whole tree and a grandchild that keeps the pipe open cannot hang the reader
/// (M2-R6). `None` when it could not be started.
pub(crate) fn run_captured(
    mut c: std::process::Command,
    timeout: std::time::Duration,
) -> Result<Captured, String> {
    use std::io::Read;
    use std::process::Stdio;
    use std::sync::mpsc::channel;
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::hide_console(&mut c);
    crate::provider::strip_provider_env(&mut c);
    let am_term::job::Gated { mut child, job } = am_term::job::spawn_gated(&mut c)
        .map_err(|e| first_line(&format!("could not start: {e}")))?;
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf); // a closed pipe ends the read; nothing to report
            }
            let _ = tx.send(buf); // the receiver may have given up
        });
        rx
    };
    let out_rx = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err_rx = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let start = std::time::Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() >= timeout => {
                timed_out = true;
                job.terminate();
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(e) => {
                job.terminate();
                let _ = child.wait();
                return Err(first_line(&e.to_string()));
            }
        }
    };
    // The tree ends with the job; a pipe held by a stray grandchild is not waited for.
    job.terminate();
    drop(job);
    let grace = std::time::Duration::from_secs(2);
    let stdout = out_rx.recv_timeout(grace).unwrap_or_default();
    let stderr = err_rx.recv_timeout(grace).unwrap_or_default();
    Ok(Captured {
        ok: status.is_some_and(|s| s.success()) && !timed_out,
        code: status.and_then(|s| s.code()).unwrap_or(-1),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        timed_out,
    })
}

/// A shell line is run by `cmd /C` on Windows: free text with a command separator or a
/// redirect would run as another command (M2-R10). Such a line is refused.
pub(crate) fn shell_line_is_plain(line: &str) -> bool {
    !line.is_empty()
        && !line
            .chars()
            .any(|c| matches!(c, '&' | '|' | '<' | '>' | '^' | '%' | '\n' | '\r' | '\0'))
}

/// Run one shell line without a terminal; the first non-empty output line and whether it
/// exited 0. `None` when it could not be started, or when the line holds a command separator,
/// a redirect or a newline.
pub fn run_shell(line: &str) -> Option<(bool, String)> {
    if !shell_line_is_plain(line) {
        return None;
    }
    let mut c = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", line]);
        c
    } else {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", line]);
        c
    };
    for k in crate::provider::env_to_remove(false) {
        c.env_remove(k);
    }
    let out = run_captured(c, std::time::Duration::from_secs(20)).ok()?;
    if out.timed_out {
        return None;
    }
    let text = if out.stdout.is_empty() {
        &out.stderr
    } else {
        &out.stdout
    }
    .lines()
    .find(|l| !l.trim().is_empty())
    .unwrap_or("")
    .trim()
    .to_string();
    Some((out.ok, text))
}

/// Run a provider command with `args` and a timeout, API key env vars removed, returning full
/// stdout when it exits 0 without timing out.
pub(crate) fn run_stdout(
    command: &str,
    args: &[&str],
    timeout: std::time::Duration,
) -> Option<String> {
    run_stdout_result(command, args, timeout).ok()
}

/// Like [`run_stdout`], but returns a bounded diagnostic category for failures (HFM-4, M4).
pub(crate) fn run_stdout_result(
    command: &str,
    args: &[&str],
    timeout: std::time::Duration,
) -> Result<String, String> {
    let mut parts = crate::provider::split_command(command);
    if parts.is_empty() {
        return Err("the command is empty".into());
    }
    let first = parts.remove(0);
    let (program, mut pre) =
        resolve_program(&first).map_err(|_| am_core::limits::DIAG_NOT_FOUND.to_owned())?;
    pre.extend(parts);
    let mut c = std::process::Command::new(program);
    c.args(pre).args(args);
    for k in crate::provider::env_to_remove(false) {
        c.env_remove(k);
    }
    let out = run_captured(c, timeout)?;
    if out.timed_out {
        return Err(format!("timed out after {}s", timeout.as_secs()));
    }
    if !out.ok {
        return Err(first_line(&out.stderr));
    }
    Ok(out.stdout)
}

/// OpenCode `auth list` prints one line per stored credential, e.g. `OpenCode Console  Personal  stored`
/// (a terminal adds ANSI colour and a bullet). A line saying `stored`, `oauth` or `api` is a login.
fn opencode_has_credential(line: &str) -> bool {
    let mut plain = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for n in chars.by_ref() {
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(c);
        }
    }
    let l = plain.to_lowercase();
    !l.contains("0 credentials")
        && (l.contains("stored") || l.contains("oauth") || l.split_whitespace().any(|w| w == "api"))
}

/// Install check (PATH and `--version`) and, when `with_login`, the provider's own login command.
/// `login_unverifiable` is true when the configured login command is the placeholder for a CLI
/// with no non-interactive check (Gemini): the login is then reported as unverified.
/// `output_unrecognised` makes an exit 0 count as unverified too (OpenCode: its output is not
/// known).
pub fn check_install_login(
    custom: bool,
    command: &str,
    login_command: &str,
    login_unverifiable: bool,
    output_unrecognised: bool,
    with_login: bool,
) -> InstallCheck {
    let mut r = InstallCheck {
        path: None,
        version: None,
        state: InstallLogin::NoCheck,
        detail: String::new(),
        login_ran: with_login,
    };
    if custom {
        r.version = Some("n/a".into());
        r.path = Some("n/a".into());
        r.detail = "No login check for custom commands.".into();
        return r;
    }
    let exe = command.split_whitespace().next().unwrap_or("");
    let Some(found) = find_on_path(exe) else {
        r.state = InstallLogin::NotInstalled;
        r.detail = am_core::limits::DIAG_NOT_FOUND.to_owned();
        return r;
    };
    r.path = Some(found.display().to_string());
    r.version = run_shell(&format!("{command} --version"))
        .filter(|(ok, _)| *ok)
        .map(|(_, v)| am_core::limits::redact_display(&v, 160));
    if !with_login {
        r.state = InstallLogin::Unverified;
        return r;
    }
    if login_command.is_empty() || login_unverifiable {
        r.state = InstallLogin::Unverified;
        r.detail = "No non-interactive login check is known. Set one here, or start an agent and watch for the sign-in prompt.".into();
        return r;
    }
    match run_shell(login_command) {
        Some((true, text)) if output_unrecognised && opencode_has_credential(&text) => {
            r.state = InstallLogin::LoggedIn;
            r.detail = "login check succeeded".into();
        }
        Some((true, _)) if output_unrecognised => {
            r.state = InstallLogin::Unverified;
            r.detail = "login output not recognised".into();
        }
        Some((true, _)) => {
            r.state = InstallLogin::LoggedIn;
            r.detail = "login check succeeded".into();
        }
        Some((false, text)) => {
            r.state = InstallLogin::NotLoggedIn;
            r.detail = first_line(&text);
        }
        None => {
            r.state = InstallLogin::Unverified;
            r.detail = "The check command could not be run.".into();
        }
    }
    r
}

/// One row of the tools list in settings (Claude Code, Antigravity, git).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCheck {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

/// The settings tool rows: `claude` and `git` are run with `--version`; Antigravity has no
/// launch command set by default.
pub fn tool_checks() -> Vec<ToolCheck> {
    let version = |prog: &str| -> Option<String> {
        run_shell(&format!("{prog} --version"))
            .filter(|(ok, _)| *ok)
            .map(|(_, v)| am_core::limits::redact_display(&v, 160))
    };
    let claude = version("claude");
    let git = version("git");
    vec![
        ToolCheck {
            name: "Claude Code".into(),
            ok: claude.is_some(),
            detail: match claude {
                Some(v) => format!("{v} · uses your signed-in subscription"),
                None => "`claude` not found on PATH. Set the full path in settings.".into(),
            },
        },
        ToolCheck {
            name: "Antigravity".into(),
            ok: false,
            detail: "Launch command not set. Agents use the generic adapter: no tokens, cost or context %.".into(),
        },
        ToolCheck {
            name: "git".into(),
            ok: git.is_some(),
            detail: match git {
                Some(v) => format!("{v} · worktrees available for temps"),
                None => "git not found: temps cannot be isolated in a worktree.".into(),
            },
        },
    ]
}

#[cfg(test)]
mod install_tests {
    use super::*;

    fn shell() -> &'static str {
        if cfg!(windows) {
            "cmd"
        } else {
            "sh"
        }
    }

    #[test]
    fn a_missing_command_is_not_installed() {
        let r = check_install_login(
            false,
            "definitely-not-a-real-cli-xyz",
            "x",
            false,
            false,
            true,
        );
        assert_eq!(r.state, InstallLogin::NotInstalled);
        assert!(r.path.is_none());
        assert!(r.detail.contains("not found on PATH"));
    }

    #[test]
    fn a_custom_command_has_no_check() {
        let r = check_install_login(true, "anything", "", false, false, true);
        assert_eq!(r.state, InstallLogin::NoCheck);
        assert_eq!(r.version.as_deref(), Some("n/a"));
    }

    #[test]
    fn install_only_check_stops_before_the_login() {
        let r = check_install_login(false, shell(), "exit 1", false, false, false);
        assert_eq!(r.state, InstallLogin::Unverified);
        assert!(!r.login_ran);
        assert!(r.path.is_some());
    }

    #[test]
    fn exit_codes_decide_the_login() {
        let ok = check_install_login(false, shell(), "exit 0", false, false, true);
        assert_eq!(ok.state, InstallLogin::LoggedIn);
        let bad = check_install_login(false, shell(), "exit 3", false, false, true);
        assert_eq!(bad.state, InstallLogin::NotLoggedIn);
        let oc = check_install_login(false, shell(), "exit 0", false, true, true);
        assert_eq!(oc.state, InstallLogin::Unverified);
        let unk = check_install_login(false, shell(), "exit 0", true, false, true);
        assert_eq!(unk.state, InstallLogin::Unverified);
    }
}

#[cfg(test)]
mod m9_tests {
    use super::*;

    #[test]
    fn a_line_with_a_separator_or_redirect_is_not_run() {
        assert!(shell_line_is_plain("claude auth status"));
        for bad in [
            "a && b",
            "a | b",
            "a > f",
            "a ^ b",
            "echo %PATH%",
            "a\nb",
            "",
        ] {
            assert!(!shell_line_is_plain(bad), "{bad:?}");
            assert!(run_shell(bad).is_none());
        }
    }

    #[test]
    fn a_hung_command_is_killed_at_the_time_limit() {
        let mut c = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "ping -n 30 127.0.0.1"]);
            c
        } else {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", "sleep 30"]);
            c
        };
        c.env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default());
        let t = std::time::Instant::now();
        let out = run_captured(c, std::time::Duration::from_millis(600)).unwrap();
        assert!(out.timed_out && !out.ok);
        assert!(t.elapsed() < std::time::Duration::from_secs(8));
    }

    /// M9-2: the login check (`SystemRunner`) must not wait for a grandchild that keeps the
    /// pipe open after the direct child has exited (a `.cmd` shim does this).
    #[cfg(windows)]
    #[test]
    fn the_login_check_does_not_hang_on_a_grandchild_holding_the_pipe() {
        let t = std::time::Instant::now();
        let out = SystemRunner.run(
            "cmd /C start /b ping -n 30 127.0.0.1",
            &[],
            std::time::Duration::from_secs(10),
        );
        assert!(out.is_some(), "the check returned an answer");
        assert!(
            t.elapsed() < std::time::Duration::from_secs(8),
            "took {:?}",
            t.elapsed()
        );
    }

    #[test]
    fn the_login_check_reports_the_exit_code_and_both_streams() {
        let (cmd, args): (&str, Vec<&str>) = if cfg!(windows) {
            ("cmd /C", vec!["echo out-m9 & echo err-m9 1>&2 & exit 3"])
        } else {
            ("sh -c", vec!["echo out-m9; echo err-m9 >&2; exit 3"])
        };
        let o = SystemRunner
            .run(cmd, &args, std::time::Duration::from_secs(10))
            .unwrap();
        assert_eq!(o.code, 3);
        assert!(
            o.text.contains("out-m9") && o.text.contains("err-m9"),
            "{:?}",
            o.text
        );
    }

    #[test]
    fn output_is_captured_and_the_exit_code_is_seen() {
        let (ok, text) = run_shell("echo hello-m9").unwrap();
        assert!(ok);
        assert_eq!(text, "hello-m9");
    }
}

#[cfg(test)]
mod opencode_credential_tests {
    use super::opencode_has_credential;

    #[test]
    fn auth_list_lines_are_recognised() {
        assert!(opencode_has_credential(
            "OpenCode Console  Personal                    stored"
        ));
        assert!(opencode_has_credential("\x1b[32m●\x1b[0m  Anthropic oauth"));
        assert!(opencode_has_credential("OpenAI api"));
        assert!(!opencode_has_credential("0 credentials"));
        assert!(!opencode_has_credential(""));
    }
}
