//! Starting and stopping an agent's CLI, login checks and brief tests.

use crate::api::*;
use crate::brief::{self, BriefPlan, BriefTracker};
use crate::floor::{now_iso, Floor};
use crate::protocol;
use crate::provider::{inherited_env_to_remove, is_api_credential_var, BriefAtLaunch, LaunchCtx};
use crate::provider_login::{LoginState, SystemRunner};
use crate::runtime::*;
use am_core::eventlog::EventKind;
use am_core::queue::{Queue, QueueItem};
use am_core::registry::{AgentState, NewAgent, PermissionMode};
use am_term::{PtySession, SpawnConfig, TermEvent};
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Instant;

impl Floor {
    pub(crate) fn ensure_runtime(&mut self, id: &str) {
        if !self.rts.contains_key(id) {
            let queue = Queue::load(&self.layout, id).unwrap_or_else(|e| {
                self.fault(
                    "queue.read",
                    Some(id),
                    format!("queue of {id} could not be read, starting empty: {e}"),
                );
                Queue::default()
            });
            self.rts.insert(id.to_owned(), Runtime::new(queue));
        }
    }

    pub(crate) fn session_id_file(&self, id: &str) -> PathBuf {
        self.layout.agent(id).telemetry().join("session-id")
    }

    /// Delete the saved session id, so the next start is fresh. False when it is still there.
    pub(crate) fn forget_session(&mut self, id: &str) -> bool {
        match std::fs::remove_file(self.session_id_file(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                self.fault(
                    "session.file",
                    Some(id),
                    format!("cannot delete the saved session id: {e}"),
                );
                false
            }
            _ => true,
        }
    }

    /// `--resume` named a session the CLI does not have: forget it and start fresh, once (the
    /// fresh start resumes nothing, so it cannot come back here).
    pub(crate) fn start_fresh_after_failed_resume(&mut self, id: &str, stale: &str) {
        // Without the delete the next start would resume the same session again.
        if !self.forget_session(id) {
            if let Some(rt) = self.rts.get_mut(id) {
                rt.session_missing = true;
            }
            return;
        }
        self.log(
            EventKind::Spawn,
            Some(id),
            json!({ "event": "resume-fallback", "stale_session_id": stale, "reason": "session-not-found" }),
        );
        self.start_session_now(id, None);
    }

    /// Start the CLI of an agent. `boot` is the first prompt (None = the default start brief,
    /// but only when not resuming).
    pub(crate) fn start_session(&mut self, id: &str, boot: Option<String>) {
        if self.stops.is_stopping(id) {
            return;
        }
        if self.rts.get(id).is_some_and(|r| r.alive()) {
            return;
        }
        let Some(rec) = self.registry.get(id).cloned() else {
            return;
        };
        self.ensure_runtime(id);
        if !self.cfg.start_sessions {
            return;
        }
        // Board L1: no start while the model's usage limit is reached (unless "Ignore limit").
        self.limits.refused.remove(id);
        if let Some(why) = self.start_blocked_by_limit(&rec, chrono::Utc::now()) {
            self.block_start_by_limit(id, &rec.name, &why, boot, Instant::now());
            return;
        }
        // F15.3: a login check before the first start; the result is cached for 10 minutes.
        let provider = self.provider_for(&rec.provider);
        if provider.capabilities().login_check {
            match self.login.peek(&rec.provider, Instant::now()) {
                Some(st) => {
                    if st.blocks_start() {
                        self.block_start(id, &rec.name, &rec.provider, &st);
                        return;
                    }
                }
                None => {
                    if self.login_pending.iter().any(|p| p.id == id) {
                        return;
                    }
                    let cmd = self.command_for(&rec).unwrap_or_default();
                    let (tx, rx) = channel();
                    let p2 = provider.clone();
                    std::thread::spawn(move || {
                        // harmless: the receiver is gone, so nobody is waiting for it
                        let _ = tx.send(p2.check_login(&cmd, &SystemRunner));
                    });
                    self.login_pending.push(LoginPending {
                        id: id.to_owned(),
                        provider: rec.provider.clone(),
                        boot,
                        rx,
                    });
                    if let Some(rt) = self.rts.get_mut(id) {
                        rt.login_checking = true;
                        rt.not_logged_in = None;
                    }
                    return;
                }
            }
        }
        self.start_session_now(id, boot);
    }

    /// The start is refused because the model's usage limit is reached: shown as the start error.
    /// The agent is remembered and started again when the limit lets it (see
    /// `retry_refused_starts`); the lead is told once per 60 minutes per agent.
    pub(crate) fn block_start_by_limit(
        &mut self,
        id: &str,
        name: &str,
        why: &str,
        boot: Option<String>,
        at: Instant,
    ) {
        if let Some(rt) = self.rts.get_mut(id) {
            rt.start_error = Some(why.to_owned());
            rt.login_checking = false;
        }
        self.limits.refused.insert(id.to_owned(), boot);
        self.log(
            EventKind::Limit,
            Some(id),
            json!({ "level": "start-blocked", "reason": why }),
        );
        self.fault("limit.start", Some(id), format!("{name}: {why}"));
        if id != am_core::layout::LEAD_ID {
            let _ = self.note_limit_status(
                id,
                &format!("Agent {name} not started: usage limit reached"),
                &format!(
                    "Agent `{id}` was not started: {why}. It starts by itself after the reset, or at once when \"Ignore limit\" is turned on for its model, or when the user restarts it."
                ),
                at,
            );
        }
        self.qdirty.insert(id.to_owned());
    }

    pub(crate) fn block_start(&mut self, id: &str, name: &str, provider: &str, st: &LoginState) {
        let reason = match st {
            LoginState::NotLoggedIn(r) => r.clone(),
            _ => String::new(),
        };
        let msg = format!("not logged in ({provider}): {reason}");
        if let Some(rt) = self.rts.get_mut(id) {
            rt.not_logged_in = Some(reason.clone());
            rt.start_error = Some(msg.clone());
            rt.login_checking = false;
        }
        self.fault("provider.login", None, format!("{name}: {msg}"));
        self.log(
            EventKind::LoginCheck,
            Some(id),
            json!({ "provider": provider, "state": "not-logged-in", "detail": reason, "started": false }),
        );
        self.qdirty.insert(id.to_owned());
    }

    /// Collect finished login checks: start the waiting agents, answer test buttons.
    pub(crate) fn poll_login(&mut self) {
        let mut done: Vec<(LoginPending, LoginState)> = vec![];
        let mut i = 0;
        while i < self.login_pending.len() {
            match self.login_pending[i].rx.try_recv() {
                Ok(st) => done.push((self.login_pending.remove(i), st)),
                Err(TryRecvError::Empty) => i += 1,
                Err(TryRecvError::Disconnected) => {
                    let p = self.login_pending.remove(i);
                    done.push((
                        p,
                        LoginState::Unknown("the check ended without an answer".into()),
                    ));
                }
            }
        }
        for (p, st) in done {
            self.login.put(&p.provider, Instant::now(), st.clone());
            self.log(
                EventKind::LoginCheck,
                Some(&p.id),
                json!({ "provider": p.provider, "state": login_name(&st), "started": !st.blocks_start() }),
            );
            if let Some(rt) = self.rts.get_mut(&p.id) {
                rt.login_checking = false;
            }
            let still = self
                .registry
                .get(&p.id)
                .is_some_and(|r| !r.archived && self.rts.get(&p.id).is_some_and(|rt| !rt.alive()));
            if !still {
                continue;
            }
            if st.blocks_start() {
                let name = self
                    .registry
                    .get(&p.id)
                    .map(|r| r.name.clone())
                    .unwrap_or_default();
                self.block_start(&p.id, &name, &p.provider, &st);
            } else {
                self.start_session_now(&p.id, p.boot);
            }
        }
        let mut i = 0;
        while i < self.login_tests.len() {
            match self.login_tests[i].1.try_recv() {
                Ok(st) => {
                    let (prov, _) = self.login_tests.remove(i);
                    self.login.put(&prov, Instant::now(), st.clone());
                    self.emit(EngineEvent::LoginChecked(login_result(&prov, &st)));
                }
                Err(TryRecvError::Empty) => i += 1,
                Err(TryRecvError::Disconnected) => {
                    let (prov, _) = self.login_tests.remove(i);
                    let st = LoginState::Unknown("the check ended without an answer".into());
                    self.emit(EngineEvent::LoginChecked(login_result(&prov, &st)));
                }
            }
        }
    }

    pub(crate) fn test_login(&mut self, provider: &str) {
        let p = self.provider_for(provider);
        let cmd = self
            .providers
            .infos()
            .into_iter()
            .find(|i| i.name == crate::provider_screen::canonical(provider))
            .map(|i| i.command)
            .unwrap_or_default();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // harmless: the receiver is gone, so nobody is waiting for it
            let _ = tx.send(p.check_login(&cmd, &SystemRunner));
        });
        self.login_tests.push((provider.to_owned(), rx));
    }

    /// Brief-delivery test: a throwaway agent on `provider` starts with the normal brief; the test
    /// passes when the brief is proven, fails on `brief unconfirmed`, a failed start or a timeout.
    /// The agent is removed afterwards (it shows on the floor while the test runs).
    pub(crate) fn test_brief(&mut self, provider: &str) {
        let canon = crate::provider_screen::canonical(provider);
        if self.brief_tests.iter().any(|(_, p, _)| p == &canon) {
            return;
        }
        let new = NewAgent {
            name: format!("brief-test-{canon}"),
            cwd: self.layout.floor().to_path_buf(),
            provider: canon.clone(),
            model: String::new(),
            duty: String::new(),
            role: "Brief delivery test".into(),
            goal: "Answer with the code from your brief, then wait.".into(),
            permission_mode: PermissionMode::Ask,
            is_temp: false,
            parent: None,
            branch: None,
            token_cap: None,
            command: None,
            allow_api_keys: false,
            skip_permissions: None,
            fixed_id: None,
        };
        match self.registry.add(&self.layout, new) {
            Ok(rec) => {
                self.brief_tests
                    .push((rec.id.clone(), canon, Instant::now()));
                self.start_session(&rec.id, None);
                self.emit_view(true);
            }
            Err(e) => self.fault(
                "session.brief_test",
                None,
                format!("cannot start the brief test: {e}"),
            ),
        }
    }

    pub(crate) fn poll_brief_tests(&mut self) {
        let limit = self.cfg.brief_timeout * 2 + std::time::Duration::from_secs(20);
        let mut finished: Vec<(usize, bool, String)> = vec![];
        for (i, (id, _, since)) in self.brief_tests.iter().enumerate() {
            let Some(rt) = self.rts.get(id) else {
                finished.push((i, false, "the test agent disappeared".into()));
                continue;
            };
            let secs = since.elapsed().as_secs_f32();
            // A provider without a launch brief gets it as a queue item: delivered = proven.
            let queue_done = rt.brief_plan.is_some()
                && rt.brief.is_none()
                && !rt.login_checking
                && rt.session.is_some()
                && rt.queue.open_count() == 0
                && secs > 2.0;
            if rt.brief_confirmed || queue_done {
                finished.push((i, true, format!("Passed in {secs:.1} s")));
            } else if rt.brief_unconfirmed {
                finished.push((
                    i,
                    false,
                    "Brief unconfirmed: no hook, screen or acknowledgement proof; retried once"
                        .into(),
                ));
            } else if let Some(e) = rt.not_logged_in.clone().or_else(|| rt.start_error.clone()) {
                finished.push((i, false, e));
            } else if since.elapsed() > limit {
                finished.push((i, false, "timed out waiting for proof of the brief".into()));
            }
        }
        for (i, ok, detail) in finished.into_iter().rev() {
            let (id, provider, _) = self.brief_tests.remove(i);
            self.stop_session_async(
                &id,
                crate::stop::AfterStop::FinalizeRemove { log_remove: false },
            );
            self.emit(EngineEvent::BriefTested(BriefTestResult {
                provider,
                ok,
                detail,
            }));
            self.emit_view(true);
        }
    }

    /// Start the CLI of an agent now (login already checked).
    pub(crate) fn start_session_now(&mut self, id: &str, boot: Option<String>) {
        let Some(rec) = self.registry.get(id).cloned() else {
            return;
        };
        self.ensure_runtime(id);
        let provider = self.provider_for(&rec.provider);
        let saved_session = std::fs::read_to_string(self.session_id_file(id))
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let resume =
            provider.supports_session_resume() && saved_session.is_some() && boot.is_none();
        // The start brief carries a one-time code (F15.4). A CLI that takes a first prompt at
        // launch gets it on the launch line; otherwise it is the first queue item.
        let mut plan: Option<BriefPlan> = None;
        let mut at_launch = false;
        if !resume {
            self.scan_workflow(false);
            let wf = self.workflow_path_for_agent(&rec);
            let body = boot
                .clone()
                .unwrap_or_else(|| protocol::start_prompt(&self.layout, &rec, wf.as_deref()));
            match brief::prepare(&self.layout, id, &body, &brief::new_code()) {
                Ok(p) => plan = Some(p),
                Err(e) => self.fault(
                    "session.brief_prepare",
                    None,
                    format!("brief for {} could not be prepared: {e}", rec.name),
                ),
            }
            at_launch =
                plan.is_some() && provider.capabilities().brief_at_launch != BriefAtLaunch::No;
        }
        // F21.3: the override, else the provider/model setting, decides at every launch and resume.
        let (skip, skip_src) = self.skip_for(&rec);
        let launch_rec = crate::skip::launch_record(&rec, skip);
        let resumed_session = saved_session.clone().filter(|_| resume);
        let ctx = LaunchCtx {
            layout: &self.layout,
            agent: &launch_rec,
            resume,
            command: self.command_for(&rec),
            hook_exe: &self.cfg.hook_exe,
            session_id: saved_session,
        };
        // F15.6: no trust dialog for Claude Code. A failure is logged, not fatal: the on-screen
        // answer below still covers it.
        if self.cfg.trust_folders && provider.name() == "claude" {
            let cfg_path = self
                .cfg
                .claude_config_path
                .clone()
                .or_else(crate::trust::default_claude_json);
            if let Some(p) = cfg_path {
                // Every folder Claude Code will see: its working folder and each `--add-dir`.
                let agent_dir = self.layout.agent(id).dir().to_path_buf();
                let floor = self.layout.floor().to_path_buf();
                let folders: [&std::path::Path; 3] = [&rec.cwd, &agent_dir, &floor];
                match crate::trust::mark_trusted_many(&p, &folders) {
                    Ok(changed) => {
                        self.log(
                            EventKind::Spawn,
                            Some(id),
                            json!({ "event": "folder-trusted", "written": changed, "folders": folders.len() }),
                        );
                        self.log(
                            EventKind::TrustAccepted,
                            Some(id),
                            json!({ "via": "config", "written": changed }),
                        );
                    }
                    Err(e) => self.fault(
                        "session.trust",
                        Some(id),
                        format!(
                            "could not mark {} trusted in {}: {e}",
                            rec.cwd.display(),
                            p.display()
                        ),
                    ),
                }
            }
        }
        let launch_prompt = if at_launch {
            plan.as_ref().map(|p| p.launch_prompt.clone())
        } else {
            None
        };
        let spec = match provider.launch_with_brief(&ctx, launch_prompt.as_deref()) {
            Ok(s) => s,
            Err(e) => {
                let msg = format!("cannot start {}: {e}", rec.name);
                self.rts.get_mut(id).unwrap().start_error = Some(msg.clone());
                self.fault("session.start", Some(id), msg.clone());
                self.log(EventKind::Exit, Some(id), json!({ "error": msg }));
                return;
            }
        };
        let brief_timeout = self.cfg.brief_timeout;
        let rt = self.rts.get_mut(id).unwrap();
        let dirty = rt.dirty.clone();
        let mut sc = SpawnConfig::new(spec.program.clone());
        sc.args = spec.args.clone();
        sc.cwd = Some(rec.cwd.clone());
        sc.env = spec.env.clone();
        let allow_explicit_keys =
            rec.allow_api_keys || self.providers.allows_api_keys(&rec.provider);
        sc.env_remove = inherited_env_to_remove();
        sc.env_remove.extend(spec.env_remove.iter().cloned());
        sc.env.retain(|(k, _)| {
            if is_api_credential_var(k) {
                allow_explicit_keys
            } else {
                !sc.env_remove.iter().any(|r| r.eq_ignore_ascii_case(k))
            }
        });
        sc.rows = self.cfg.term_rows;
        sc.cols = self.cfg.term_cols;
        sc.notify = Some(Arc::new(move |e| {
            if matches!(e, TermEvent::Output | TermEvent::Exited(_)) {
                dirty.store(true, Ordering::Release);
            }
        }));
        // The raw telemetry file has no other cap: rename it now, while no hook is writing.
        match am_core::activity::cap_telemetry(
            &self.layout.agent(id),
            am_core::activity::TELEMETRY_CAP_BYTES,
        ) {
            Ok(true) => {
                self.board.forget_telemetry_offset(id);
            }
            Ok(false) => {}
            Err(e) => self.fault(
                "activity.telemetry_cap",
                Some(id),
                format!("cannot rotate the telemetry file: {e}"),
            ),
        }
        match PtySession::spawn(sc) {
            Ok(s) => {
                let s = Arc::new(s);
                let tele_len = std::fs::metadata(self.layout.agent(id).telemetry_events())
                    .map(|m| m.len())
                    .unwrap_or(0);
                let rt = self.rts.get_mut(id).unwrap();
                rt.session = Some(s.clone());
                rt.launched_skip = Some(skip);
                rt.started_at = Instant::now();
                rt.last_tele_at = Instant::now();
                rt.state = AgentState::Idle;
                rt.ready = false;
                rt.telemetry_seen = false;
                rt.session_missing = false;
                rt.pending_session_id = None;
                rt.resumed_session = resumed_session;
                rt.tele_offset = tele_len;
                rt.exit_logged = false;
                rt.reset_queue_for_start();
                rt.start_error = None;
                rt.last_active = Some(now_iso());
                rt.dirty.store(true, Ordering::Release);
                rt.brief = None;
                rt.brief_plan = None;
                rt.brief_unconfirmed = false;
                rt.brief_reported = false;
                rt.brief_confirmed = false;
                rt.startup.reset();
                rt.reset_model(&crate::model_detect::agy_log_path(
                    self.layout.agent(id).dir(),
                ));
                rt.login_checking = false;
                rt.not_logged_in = None;
                self.sleep.wake_failed.remove(id);
                self.sleep.deferred_awake.insert(id.to_owned());
                self.sleep.note_activity(id);
                if let Some(p) = plan {
                    if at_launch {
                        let mut t = BriefTracker::with_timeout(p.code.clone(), brief_timeout);
                        t.mark_sent(Instant::now());
                        rt.brief = Some(t);
                    } else {
                        rt.queue.add_forced(
                            QueueItem::brief(p.full_text.clone(), Some(p.code.clone())),
                            true,
                        );
                    }
                    rt.brief_plan = Some(p);
                }
                self.qdirty.insert(id.to_owned());
                self.terminals.lock().unwrap().insert(id.to_owned(), s);
                self.log(EventKind::Spawn, Some(id), json!({ "program": spec.program, "args": spec.args, "resume": resume, "provider": rec.provider, "skipPermissions": skip, "skipSource": if skip_src == crate::skip::SkipSource::Agent { "agent" } else { "setting" } }));
            }
            Err(e) => {
                let msg = format!("cannot start {}: {e}", rec.name);
                self.rts.get_mut(id).unwrap().start_error = Some(msg.clone());
                self.fault("session.start", Some(id), msg.clone());
                self.log(EventKind::Exit, Some(id), json!({ "error": msg }));
            }
        }
    }

    #[cfg_attr(not(feature = "media"), allow(dead_code))]
    pub(crate) fn stop_session(&mut self, id: &str) {
        let _ = self.stop_session_inner(id, false);
    }

    /// Stop the session for non-blocking temp teardown: kills the process tree on a short-lived
    /// thread so the engine thread never blocks inside [`PtySession::kill`].
    pub(crate) fn stop_session_for_teardown(
        &mut self,
        id: &str,
    ) -> (Option<Arc<PtySession>>, Option<Receiver<()>>) {
        self.stop_session_inner(id, true)
    }

    fn stop_session_inner(
        &mut self,
        id: &str,
        kill_async: bool,
    ) -> (Option<Arc<PtySession>>, Option<Receiver<()>>) {
        self.login_pending.retain(|p| p.id != id);
        self.cancels.pending.remove(id);
        self.cancels.dirty_input.remove(id);
        let mut close_turn = false;
        let mut log_exit = false;
        let mut killed: (Option<Arc<PtySession>>, Option<Receiver<()>>) = (None, None);
        if let Some(rt) = self.rts.get_mut(id) {
            if let Some(s) = rt.session.take() {
                if kill_async {
                    let rx = if s.is_exited() {
                        None
                    } else {
                        let (tx, rx) = channel();
                        let s_kill = s.clone();
                        std::thread::spawn(move || {
                            s_kill.kill();
                            // harmless: receiver may have timed out or been dropped on close
                            let _ = tx.send(());
                        });
                        Some(rx)
                    };
                    killed = (Some(s), rx);
                } else {
                    s.kill();
                }
                if !rt.exit_logged {
                    rt.exit_logged = true;
                    log_exit = true;
                }
            }
            close_turn = log_exit || rt.quiet_turn_open || rt.state == AgentState::Active;
            rt.reset_queue_for_start();
            rt.state = AgentState::Idle;
            if kill_async {
                self.qdirty.remove(id);
            } else {
                self.qdirty.insert(id.to_owned());
            }
        }
        if close_turn {
            let outcome = crate::runtime::TurnOutcome {
                edges: vec![crate::runtime::TurnEdge::End {
                    at: now_iso(),
                    end: "exit",
                }],
                ..Default::default()
            };
            self.activity_observe(id, &outcome);
        }
        if log_exit {
            self.log(
                EventKind::Exit,
                Some(id),
                json!({ "code": null, "stopped_by": "app" }),
            );
        }
        self.terminals.lock().unwrap().remove(id);
        killed
    }
}

pub(crate) fn login_name(st: &LoginState) -> &'static str {
    match st {
        LoginState::LoggedIn => "logged-in",
        LoginState::NotLoggedIn(_) => "not-logged-in",
        LoginState::Unknown(_) => "unknown",
        LoginState::NotRequired => "not-required",
    }
}

/// Open `command` in a new terminal window that stays open (the user signs in there).
pub(crate) fn open_login_terminal(command: &str) -> Result<(), String> {
    if command.trim().is_empty() {
        return Err("no login command is set for this provider".into());
    }
    login_terminal_command(command)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn login_terminal_command(command: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new("cmd");
    c.stdin(std::process::Stdio::null());
    crate::hide_console(&mut c);
    // `start` opens a new console window; `/k` keeps it open after the login ends.
    c.raw_arg(format!("/c start \"Log in\" cmd /k {command}"));
    c
}

#[cfg(not(windows))]
fn login_terminal_command(command: &str) -> std::process::Command {
    let mut c = std::process::Command::new("x-terminal-emulator");
    c.args(["-e", "sh", "-c", &format!("{command}; exec \"$SHELL\"")]);
    c
}

pub(crate) fn login_result(provider: &str, st: &LoginState) -> LoginResult {
    let (status, detail) = match st {
        LoginState::LoggedIn => (LoginStatus::LoggedIn, String::new()),
        LoginState::NotLoggedIn(r) => (LoginStatus::NotLoggedIn, r.clone()),
        LoginState::Unknown(r) => (LoginStatus::Unknown, r.clone()),
        LoginState::NotRequired => (LoginStatus::NotRequired, String::new()),
    };
    LoginResult {
        provider: provider.to_owned(),
        status,
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::login_terminal_command;

    #[test]
    fn login_terminal_command_wraps_expected_shell() {
        let cmd = login_terminal_command("claude login");
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        if cfg!(windows) {
            assert_eq!(cmd.get_program().to_string_lossy(), "cmd");
            assert_eq!(args, vec!["/c start \"Log in\" cmd /k claude login"]);
        } else {
            assert_eq!(cmd.get_program().to_string_lossy(), "x-terminal-emulator");
            assert_eq!(
                args,
                vec!["-e", "sh", "-c", "claude login; exec \"$SHELL\""]
            );
        }
    }
}
