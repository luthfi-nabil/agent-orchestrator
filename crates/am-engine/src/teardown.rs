//! Non-blocking temp teardown across engine ticks (AMN-68, `review-m11.md` S4).
//!
//! Stopping or finishing a temp never sleeps on the engine thread:
//! - Phase 1 (`WaitingExit`): stop the session (terminating its tree and polling exit off-thread)
//!   and wait across `Floor::tick()` calls up to [`EngineConfig::teardown_exit_timeout`] (3 s).
//! - Phase 2 (`CleaningWorktree`): if `worktree.json` exists, run [`git::finish_worktree`] on a
//!   short-lived worker thread and poll its `mpsc::Receiver` via `try_recv()`.
//! - Delivery & Phase 3 (`WaitingDelivery` / `RemovingDir`): deliver any deferred `done` report
//!   with the worktree/teardown note appended, retry `remove_dir_all` across ticks up to
//!   [`EngineConfig::teardown_dir_timeout`] (2 s) on transient file locks, then drop registry,
//!   runtime, terminal, cancels (S7), index, and log `EventKind::TempDone`, deliver any `stopped`
//!   message, and notify `notes_temp_ended` / `assist_temp_ended`.

use crate::floor::Floor;
use crate::git;
use am_core::eventlog::EventKind;
use am_core::message::MessageDraft;
use am_term::PtySession;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(test)]
use std::collections::HashMap;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};

/// What must be delivered when a temp's process and worktree have been cleaned up.
pub(crate) enum TeardownOnDone {
    None,
    Stopped {
        parent: String,
    },
    DoneToChat {
        path: PathBuf,
        draft: MessageDraft,
        hops: u32,
    },
    DoneToAgents {
        path: PathBuf,
        draft: MessageDraft,
        recipients: Vec<String>,
        msg_ids: Vec<String>,
        hops: u32,
    },
}

enum Phase {
    WaitingExit {
        session: Option<Arc<PtySession>>,
        kill_done: Option<Receiver<()>>,
        deadline: Instant,
    },
    CleaningWorktree {
        rx: Receiver<Result<git::Finished, String>>,
        join: Option<JoinHandle<()>>,
    },
    WaitingDelivery,
    RemovingDir {
        deadline: Instant,
    },
}

struct TeardownJob {
    id: String,
    why: String,
    cwd: String,
    #[cfg_attr(not(feature = "media"), allow(dead_code))]
    is_assist: bool,
    on_done: TeardownOnDone,
    note: String,
    phase: Phase,
}

/// Per-floor non-blocking temp teardown state, held by [`Floor`].
#[derive(Default)]
pub(crate) struct Teardowns {
    jobs: Vec<TeardownJob>,
    #[cfg(test)]
    test_exit_holds: HashMap<String, Arc<AtomicBool>>,
    #[cfg(test)]
    test_dir_locks: HashMap<String, Arc<AtomicBool>>,
}

impl Teardowns {
    pub(crate) fn is_tearing_down(&self, id: &str) -> bool {
        self.jobs.iter().any(|j| j.id == id)
    }

    #[cfg_attr(not(feature = "media"), allow(dead_code))]
    pub(crate) fn has_assist(&self) -> bool {
        self.jobs.iter().any(|j| j.is_assist)
    }

    #[cfg(test)]
    fn is_exit_held(&self, id: &str) -> bool {
        self.test_exit_holds
            .get(id)
            .is_some_and(|b| b.load(Ordering::Acquire))
    }

    #[cfg(not(test))]
    fn is_exit_held(&self, _id: &str) -> bool {
        false
    }

    #[cfg(test)]
    fn is_dir_locked(&self, id: &str) -> bool {
        self.test_dir_locks
            .get(id)
            .is_some_and(|b| b.load(Ordering::Acquire))
    }

    #[cfg(not(test))]
    fn is_dir_locked(&self, _id: &str) -> bool {
        false
    }
}

impl Drop for Teardowns {
    fn drop(&mut self) {
        for job in &mut self.jobs {
            if let Phase::CleaningWorktree { join, .. } = &mut job.phase {
                if let Some(h) = join.take() {
                    // Best-effort join on drop so a background git process does not outlive the floor.
                    let _ = h.join();
                }
            }
        }
    }
}

impl Floor {
    /// Start tearing down temp `id` without blocking the engine thread.
    pub(crate) fn teardown_start(&mut self, id: &str, why: &str, on_done: TeardownOnDone) {
        if self.teardowns.is_tearing_down(id) {
            return;
        }
        let is_assist = self.registry.get(id).is_some_and(|r| r.is_assist());
        let cwd = self
            .registry
            .get(id)
            .map(|r| r.cwd.display().to_string())
            .unwrap_or_default();
        let (session, kill_done) = self.stop_session_for_teardown(id);
        let needs_exit_wait =
            (session.is_some() && kill_done.is_some()) || self.teardowns.is_exit_held(id);
        let job = TeardownJob {
            id: id.to_owned(),
            why: why.to_owned(),
            cwd,
            is_assist,
            on_done,
            note: String::new(),
            phase: Phase::WaitingExit {
                session,
                kill_done,
                deadline: Instant::now() + self.cfg.teardown_exit_timeout,
            },
        };
        if needs_exit_wait {
            self.teardowns.jobs.push(job);
            return;
        }
        self.advance_after_exit(job);
    }

    /// Drive all in-flight temp teardowns one non-blocking tick.
    pub(crate) fn teardown_tick(&mut self) {
        if self.teardowns.jobs.is_empty() {
            return;
        }
        let ids: Vec<String> = self.teardowns.jobs.iter().map(|j| j.id.clone()).collect();
        for id in ids {
            let _ = self.step_teardown_job(&id, false);
        }
    }

    /// Called by `router` / `chat` once a deferred temp `done` delivery (including any async
    /// attachment copy) has finished or failed.
    pub(crate) fn teardown_delivery_finished(&mut self, id: &str) {
        let Some(pos) = self.teardowns.jobs.iter().position(|j| j.id == id) else {
            return;
        };
        self.teardowns.jobs[pos].phase = Phase::RemovingDir {
            deadline: Instant::now() + self.cfg.teardown_dir_timeout,
        };
        let _ = self.try_finish_dir(id, false);
    }

    /// Drain in-flight teardowns on `Floor::close` (bounded wait only on close/shutdown).
    pub(crate) fn drain_teardowns_on_close(&mut self) {
        if self.teardowns.jobs.is_empty() {
            return;
        }
        let max_wait =
            self.cfg.teardown_exit_timeout + self.cfg.teardown_dir_timeout + Duration::from_secs(3);
        let overall_deadline = Instant::now() + max_wait;
        while !self.teardowns.jobs.is_empty() && Instant::now() < overall_deadline {
            self.poll_copies();
            let mut progressed = false;
            let ids: Vec<String> = self.teardowns.jobs.iter().map(|j| j.id.clone()).collect();
            for id in ids {
                if self.step_teardown_job(&id, true) {
                    progressed = true;
                }
            }
            if !self.teardowns.jobs.is_empty() && !progressed {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let remaining = std::mem::take(&mut self.teardowns.jobs);
        for mut job in remaining {
            if let Phase::CleaningWorktree { join, .. } = &mut job.phase {
                if let Some(h) = join.take() {
                    let _ = h.join();
                }
            }
            let dir = self.layout.agent(&job.id).dir().to_path_buf();
            // Best-effort cleanup on shutdown; leftovers are swept on next Floor::open.
            let _ = try_remove_dir(&dir);
            self.finalize_teardown(job);
        }
    }

    fn step_teardown_job(&mut self, id: &str, shutdown: bool) -> bool {
        let Some(pos) = self.teardowns.jobs.iter().position(|j| j.id == id) else {
            return false;
        };
        enum Action {
            StillWaiting,
            Exited,
            WorktreeDone(Option<Result<git::Finished, String>>),
            DeliveryDone,
            CheckDir,
        }
        let held = self.teardowns.is_exit_held(id);
        let action = match &mut self.teardowns.jobs[pos].phase {
            Phase::WaitingExit {
                session,
                kill_done,
                deadline,
            } => {
                let timed_out = Instant::now() >= *deadline;
                let exited = if held {
                    false
                } else {
                    let kill_finished = kill_done.as_ref().is_none_or(|rx| match rx.try_recv() {
                        Ok(()) | Err(TryRecvError::Disconnected) => true,
                        Err(TryRecvError::Empty) => false,
                    });
                    let proc_exited = session.as_ref().is_none_or(|s| {
                        s.is_exited() && s.job_process_count().is_none_or(|c| c == 0)
                    });
                    kill_finished || proc_exited
                };
                if exited || timed_out {
                    Action::Exited
                } else {
                    Action::StillWaiting
                }
            }
            Phase::CleaningWorktree { rx, join } => match rx.try_recv() {
                Ok(res) => {
                    if let Some(h) = join.take() {
                        let _ = h.join();
                    }
                    Action::WorktreeDone(Some(res))
                }
                Err(TryRecvError::Disconnected) => {
                    if let Some(h) = join.take() {
                        let _ = h.join();
                    }
                    Action::WorktreeDone(Some(Err("worktree cleanup worker stopped".into())))
                }
                Err(TryRecvError::Empty) => Action::StillWaiting,
            },
            Phase::WaitingDelivery => {
                if shutdown && !self.composer.has_jobs_for(id) {
                    Action::DeliveryDone
                } else {
                    Action::StillWaiting
                }
            }
            Phase::RemovingDir { .. } => Action::CheckDir,
        };
        match action {
            Action::StillWaiting => false,
            Action::Exited => {
                let job = self.teardowns.jobs.remove(pos);
                self.advance_after_exit(job);
                true
            }
            Action::WorktreeDone(res) => {
                let mut job = self.teardowns.jobs.remove(pos);
                job.note = format_worktree_note(&job.id, &job.cwd, res);
                self.advance_after_worktree(job);
                true
            }
            Action::DeliveryDone => {
                self.teardown_delivery_finished(id);
                true
            }
            Action::CheckDir => self.try_finish_dir(id, shutdown),
        }
    }

    fn advance_after_exit(&mut self, mut job: TeardownJob) {
        let wt_file = self.layout.agent(&job.id).dir().join("worktree.json");
        if let Some(wt) = read_worktree(&wt_file) {
            let (rx, join) = spawn_worktree_cleanup(wt);
            job.phase = Phase::CleaningWorktree {
                rx,
                join: Some(join),
            };
            self.teardowns.jobs.push(job);
            return;
        }
        job.note = format_worktree_note(&job.id, &job.cwd, None);
        self.advance_after_worktree(job);
    }

    fn advance_after_worktree(&mut self, mut job: TeardownJob) {
        let on_done = std::mem::replace(&mut job.on_done, TeardownOnDone::None);
        match on_done {
            TeardownOnDone::DoneToChat { .. } | TeardownOnDone::DoneToAgents { .. } => {
                let id = job.id.clone();
                let note = job.note.clone();
                job.phase = Phase::WaitingDelivery;
                self.teardowns.jobs.push(job);
                self.deliver_teardown_done(&id, &note, on_done);
            }
            stopped @ TeardownOnDone::Stopped { .. } => {
                job.on_done = stopped;
                let id = job.id.clone();
                job.phase = Phase::RemovingDir {
                    deadline: Instant::now() + self.cfg.teardown_dir_timeout,
                };
                self.teardowns.jobs.push(job);
                let _ = self.try_finish_dir(&id, false);
            }
            TeardownOnDone::None => {
                let id = job.id.clone();
                job.phase = Phase::RemovingDir {
                    deadline: Instant::now() + self.cfg.teardown_dir_timeout,
                };
                self.teardowns.jobs.push(job);
                let _ = self.try_finish_dir(&id, false);
            }
        }
    }

    fn deliver_teardown_done(&mut self, id: &str, note: &str, on_done: TeardownOnDone) {
        match on_done {
            TeardownOnDone::DoneToChat {
                path,
                mut draft,
                hops,
            } => {
                draft.body = format!("{}\n\n---\n[Agent Monitor] {}", draft.body.trim_end(), note);
                self.chat_from_agent(id, &path, draft, hops, true);
            }
            TeardownOnDone::DoneToAgents {
                path,
                draft,
                recipients,
                msg_ids,
                hops,
            } => {
                self.deliver_teardown_agents(id, path, draft, recipients, msg_ids, hops, note);
            }
            TeardownOnDone::None | TeardownOnDone::Stopped { .. } => {}
        }
    }

    fn try_finish_dir(&mut self, id: &str, shutdown: bool) -> bool {
        let Some(pos) = self.teardowns.jobs.iter().position(|j| j.id == id) else {
            return false;
        };
        let deadline = match self.teardowns.jobs[pos].phase {
            Phase::RemovingDir { deadline } => deadline,
            _ => return false,
        };
        let dir = self.layout.agent(id).dir().to_path_buf();
        let res = if self.teardowns.is_dir_locked(id) {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "simulated file lock",
            ))
        } else {
            try_remove_dir(&dir)
        };
        match res {
            Ok(()) => {
                let job = self.teardowns.jobs.remove(pos);
                self.finalize_teardown(job);
                true
            }
            Err(e) if Instant::now() >= deadline || shutdown => {
                self.fault(
                    "spawner.cleanup",
                    Some(id),
                    format!(
                        "removed {id} from the floor but its folder {} could not be deleted: {e}",
                        dir.display()
                    ),
                );
                let job = self.teardowns.jobs.remove(pos);
                self.finalize_teardown(job);
                true
            }
            Err(_) => false,
        }
    }

    fn finalize_teardown(&mut self, job: TeardownJob) {
        let id = &job.id;
        let why = &job.why;
        {
            let res = self.registry.remove(&self.layout, id);
            self.note_err(
                "floor.file_write",
                None,
                "remove a temp from the registry",
                res,
            );
        }
        // A temp's queue is dropped at teardown and logged.
        if let Some(rt) = self.rts.remove(id) {
            let open = rt.queue.open_count();
            if open > 0 {
                self.log(
                    EventKind::QueueCancel,
                    Some(id),
                    json!({ "dropped": open, "why": "temp torn down" }),
                );
            }
        }
        self.qdirty.remove(id);
        self.cancels.remove_agent(id);
        self.composer.remove_agent(id);
        self.index_drop_agent(id);
        self.terminals.lock().unwrap().remove(id);
        self.activity.watched.remove(id);
        self.breaker.reset_agent(id);
        self.limits.refused.remove(id);
        if self.budgets.file.agent_limits.remove(id).is_some()
            | self.budgets.file.resume_overrides.remove(id).is_some()
        {
            self.budgets.dirty = true;
        }
        self.board.forget_telemetry_offset(id);
        if let TeardownOnDone::Stopped { parent } = job.on_done {
            self.send_app_message(
                &parent,
                &format!("Temp {id} was stopped by the user"),
                &job.note,
            );
        }
        self.log(EventKind::TempDone, Some(id), json!({ "why": why }));
        self.notes_temp_ended(id, why);
        self.assist_temp_ended(id, why);
        self.ai_job_temp_ended(id, why);
    }
}

fn read_worktree(wt_file: &Path) -> Option<git::Worktree> {
    let text = std::fs::read_to_string(wt_file).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_owned();
    Some(git::Worktree {
        path: PathBuf::from(s("path")),
        branch: s("branch"),
        repo: PathBuf::from(s("repo")),
        base_commit: s("baseCommit"),
    })
}

fn spawn_worktree_cleanup(
    wt: git::Worktree,
) -> (Receiver<Result<git::Finished, String>>, JoinHandle<()>) {
    let (tx, rx) = channel();
    let join = std::thread::spawn(move || {
        // harmless: receiver may be gone on forced shutdown
        let _ = tx.send(git::finish_worktree(&wt));
    });
    (rx, join)
}

fn format_worktree_note(
    id: &str,
    cwd: &str,
    wt_result: Option<Result<git::Finished, String>>,
) -> String {
    match wt_result {
        None => format!(
            "Temp `{id}` finished and was torn down. It ran in {cwd} (no worktree), so nothing to merge."
        ),
        Some(Ok(f)) => match f.kept_branch {
            Some(b) => format!(
                "Temp `{id}` finished and was torn down. Its work is on branch `{b}` ({} commit(s){}). Nothing was pushed; merge it yourself.",
                f.commits,
                if f.committed_leftovers { ", leftovers committed by the app" } else { "" }
            ),
            None => format!(
                "Temp `{id}` finished and was torn down. It made no commits; its branch was removed."
            ),
        },
        Some(Err(e)) => {
            format!("Temp `{id}` finished but its worktree could not be cleaned up: {e}")
        }
    }
}

fn try_remove_dir(dir: &Path) -> std::io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{EngineCommand, EngineConfig, EngineEvent};
    use crate::cancel::{CancelPhase, PendingCancel};
    use crate::floor::EventSink;
    use crate::runtime::CarriedTurn;
    use am_core::board::{Board, Status};
    use am_core::message;
    use am_core::queue::{QueueKind, QueueSource};
    use am_core::spawn::SpawnRequest;
    use std::process::Command;
    use std::sync::atomic::AtomicU64;
    use std::sync::Mutex;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "am-td-{name}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn shell_cmd() -> &'static str {
        if cfg!(windows) {
            "cmd.exe"
        } else {
            "sh"
        }
    }

    fn open_floor(
        p: &Path,
        start_sessions: bool,
        dir_timeout: Duration,
    ) -> (Floor, Arc<Mutex<Vec<EngineEvent>>>) {
        let floor_dir = p.join(".agentmonitor");
        std::fs::create_dir_all(&floor_dir).unwrap();
        let settings = json!({
            "leadProvider": "fake",
            "leadModel": "m",
            "defaultProvider": "fake",
            "defaultTempModel": "m",
            "providerCommands": { "fake": shell_cmd(), "claude": shell_cmd(), "claude2": shell_cmd() }
        });
        std::fs::write(floor_dir.join("settings.json"), settings.to_string()).unwrap();
        let cfg = EngineConfig {
            start_sessions,
            scan_every: 1,
            poll_limits: false,
            trust_folders: false,
            teardown_exit_timeout: Duration::from_secs(3),
            teardown_dir_timeout: dir_timeout,
            ..EngineConfig::default()
        };
        let events: Arc<Mutex<Vec<EngineEvent>>> = Arc::default();
        let ev = events.clone();
        let sink: EventSink = Arc::new(move |e| ev.lock().unwrap().push(e.event));
        let f = Floor::open(
            "f1".into(),
            p.to_path_buf(),
            cfg,
            sink,
            Arc::new(Mutex::new(HashMap::new())),
            Arc::default(),
            true,
        )
        .unwrap();
        (f, events)
    }

    fn spawn_req(cwd: &Path, name: &str, isolate: bool) -> SpawnRequest {
        SpawnRequest {
            objective: "work".into(),
            cwd: cwd.to_path_buf(),
            name: Some(name.into()),
            provider: Some("fake".into()),
            command: None,
            model: Some("m".into()),
            isolate: Some(isolate),
            token_cap: None,
            skip_permissions: None,
        }
    }

    #[test]
    fn stop_temp_with_slow_exiting_session_does_not_block_engine_ticks() {
        let p = temp_dir("stop-slow");
        let (mut f, _) = open_floor(&p, false, Duration::from_secs(2));
        let info = f
            .start_temp(&spawn_req(&p, "t-slow", false), "lead")
            .unwrap();
        let id = info["tempId"].as_str().unwrap().to_owned();
        assert_eq!(f.running_temp_count(), 1);

        let hold = Arc::new(AtomicBool::new(true));
        f.teardowns.test_exit_holds.insert(id.clone(), hold.clone());
        let hold_rel = hold.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            hold_rel.store(false, Ordering::Release);
        });

        let t_handle = Instant::now();
        f.handle(EngineCommand::StopTemp(id.clone()));
        assert!(
            t_handle.elapsed() < Duration::from_millis(200),
            "StopTemp blocked engine thread for {:?}",
            t_handle.elapsed()
        );
        assert_eq!(
            f.running_temp_count(),
            0,
            "slot must be freed immediately when teardown begins"
        );
        assert!(f.teardowns.is_tearing_down(&id));

        // Service another command (BoardCreate) mid-teardown and tick for ~300 ms while exit is still held.
        f.handle(EngineCommand::BoardCreate {
            title: "mid-teardown card".into(),
            status: Status::Todo,
            assignee: Some("lead".into()),
            priority: Some(1),
            deps: vec![],
            prd: None,
        });
        assert_eq!(Board::load(&f.layout).unwrap().cards.len(), 1);

        let mut max_tick = Duration::ZERO;
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(350) {
            let t0 = Instant::now();
            f.tick();
            max_tick = max_tick.max(t0.elapsed());
            assert!(
                f.teardowns.is_tearing_down(&id),
                "teardown should still be waiting for slow exit at {:?}",
                start.elapsed()
            );
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            max_tick < Duration::from_millis(200),
            "Floor::tick blocked for {max_tick:?} during teardown"
        );
        // TempDone must not be logged before exit completes.
        assert!(am_core::eventlog::read_all(&f.layout)
            .unwrap()
            .iter()
            .all(|e| e.kind != EventKind::TempDone));

        // Wait for the 700 ms hold to release and tick until finished.
        let wait_end = Instant::now();
        while f.teardowns.is_tearing_down(&id) && wait_end.elapsed() < Duration::from_secs(3) {
            let t0 = Instant::now();
            f.tick();
            max_tick = max_tick.max(t0.elapsed());
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            max_tick < Duration::from_millis(200),
            "finalizing tick blocked for {max_tick:?}"
        );
        assert!(!f.teardowns.is_tearing_down(&id));
        assert!(f.registry.get(&id).is_none());
        assert!(!f.layout.agent(&id).dir().exists());
        assert!(am_core::eventlog::read_all(&f.layout)
            .unwrap()
            .iter()
            .any(|e| e.kind == EventKind::TempDone && e.agent.as_deref() == Some(id.as_str())));
        let lead_inbox = message::list_inbox(&f.layout, "lead").unwrap();
        let stopped = lead_inbox
            .iter()
            .find(|m| m.subject.contains("stopped by the user"))
            .expect("parent received stopped message");
        assert!(stopped.body.contains("no worktree"), "{}", stopped.body);
        f.close();
        let _ = std::fs::remove_dir_all(&p);
    }

    #[test]
    fn temp_done_with_slow_exiting_session_does_not_block_and_delivers_note() {
        let p = temp_dir("done-slow");
        let (mut f, _) = open_floor(&p, false, Duration::from_secs(2));
        let info = f
            .start_temp(&spawn_req(&p, "t-done", false), "lead")
            .unwrap();
        let id = info["tempId"].as_str().unwrap().to_owned();

        let hold = Arc::new(AtomicBool::new(true));
        f.teardowns.test_exit_holds.insert(id.clone(), hold.clone());
        let hold_rel = hold.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(650));
            hold_rel.store(false, Ordering::Release);
        });

        let outbox = f.layout.agent(&id).outbox();
        std::fs::create_dir_all(&outbox).unwrap();
        std::fs::write(
            outbox.join("done.json"),
            json!({
                "to": "lead",
                "act": "done",
                "subject": "finished work",
                "body": "all tests green"
            })
            .to_string(),
        )
        .unwrap();

        let t_init = Instant::now();
        f.tick();
        assert!(
            t_init.elapsed() < Duration::from_millis(200),
            "tick initiating temp done teardown blocked for {:?}",
            t_init.elapsed()
        );
        assert_eq!(f.running_temp_count(), 0);
        assert!(f.teardowns.is_tearing_down(&id));

        // Other floor work continues while teardown waits for exit.
        f.handle(EngineCommand::BoardCreate {
            title: "other agent card".into(),
            status: Status::Todo,
            assignee: Some("lead".into()),
            priority: Some(1),
            deps: vec![],
            prd: None,
        });
        assert_eq!(Board::load(&f.layout).unwrap().cards.len(), 1);
        assert!(
            message::list_inbox(&f.layout, "lead").unwrap().is_empty(),
            "done message must wait until process/worktree teardown finishes"
        );

        let mut max_tick = Duration::ZERO;
        let start = Instant::now();
        while f.teardowns.is_tearing_down(&id) && start.elapsed() < Duration::from_secs(3) {
            let t0 = Instant::now();
            f.tick();
            max_tick = max_tick.max(t0.elapsed());
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            max_tick < Duration::from_millis(200),
            "tick blocked for {max_tick:?}"
        );
        assert!(!f.teardowns.is_tearing_down(&id));
        assert!(f.registry.get(&id).is_none());
        assert!(!f.layout.agent(&id).dir().exists());
        assert!(am_core::eventlog::read_all(&f.layout)
            .unwrap()
            .iter()
            .any(|e| e.kind == EventKind::TempDone && e.agent.as_deref() == Some(id.as_str())));
        let lead_inbox = message::list_inbox(&f.layout, "lead").unwrap();
        let report = lead_inbox
            .iter()
            .find(|m| m.subject == "finished work")
            .expect("parent received done report");
        assert!(report.body.contains("all tests green"));
        assert!(
            report.body.contains("[Agent Monitor]")
                && report.body.contains("finished and was torn down"),
            "{}",
            report.body
        );
        f.close();
        let _ = std::fs::remove_dir_all(&p);
    }

    #[test]
    fn dir_removal_retries_across_ticks_and_warns_on_timeout() {
        // Case A: transient lock clears after 150 ms -> completes cleanly with no spawner.cleanup fault.
        let p = temp_dir("dir-retry");
        let (mut f, events) = open_floor(&p, false, Duration::from_secs(2));
        let info = f
            .start_temp(&spawn_req(&p, "t-lock", false), "lead")
            .unwrap();
        let id = info["tempId"].as_str().unwrap().to_owned();
        let lock = Arc::new(AtomicBool::new(true));
        f.teardowns.test_dir_locks.insert(id.clone(), lock.clone());
        let lock_rel = lock.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            lock_rel.store(false, Ordering::Release);
        });
        f.handle(EngineCommand::StopTemp(id.clone()));
        assert!(f.teardowns.is_tearing_down(&id));
        assert!(f.layout.agent(&id).dir().exists());

        let start = Instant::now();
        while f.teardowns.is_tearing_down(&id) && start.elapsed() < Duration::from_secs(2) {
            let t0 = Instant::now();
            f.tick();
            assert!(t0.elapsed() < Duration::from_millis(100));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!f.teardowns.is_tearing_down(&id));
        assert!(!f.layout.agent(&id).dir().exists());
        assert!(!events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, EngineEvent::Fault(v) if v.code == "spawner.cleanup")));
        f.close();
        let _ = std::fs::remove_dir_all(&p);

        // Case B: persistent lock past teardown_dir_timeout -> logs spawner.cleanup warning and finishes.
        let p2 = temp_dir("dir-timeout");
        let (mut f2, events2) = open_floor(&p2, false, Duration::from_millis(100));
        let info2 = f2
            .start_temp(&spawn_req(&p2, "t-stuck", false), "lead")
            .unwrap();
        let id2 = info2["tempId"].as_str().unwrap().to_owned();
        f2.teardowns
            .test_dir_locks
            .insert(id2.clone(), Arc::new(AtomicBool::new(true)));
        f2.handle(EngineCommand::StopTemp(id2.clone()));
        let start2 = Instant::now();
        while f2.teardowns.is_tearing_down(&id2) && start2.elapsed() < Duration::from_secs(2) {
            f2.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!f2.teardowns.is_tearing_down(&id2));
        assert!(f2.registry.get(&id2).is_none());
        assert!(events2
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, EngineEvent::Fault(v) if v.code == "spawner.cleanup")));
        assert!(am_core::eventlog::read_all(&f2.layout)
            .unwrap()
            .iter()
            .any(|e| e.kind == EventKind::TempDone && e.agent.as_deref() == Some(id2.as_str())));
        f2.close();
        let _ = std::fs::remove_dir_all(&p2);
    }

    #[test]
    fn teardown_cleans_cancels_s7_state_and_retained_attachments() {
        let p = temp_dir("s7-clean");
        let (mut f, _) = open_floor(&p, false, Duration::from_secs(2));
        let info = f.start_temp(&spawn_req(&p, "t-s7", false), "lead").unwrap();
        let id = info["tempId"].as_str().unwrap().to_owned();

        f.cancels.pending.insert(
            id.clone(),
            PendingCancel {
                sent_at: Instant::now(),
                item_id: Some("q-1".into()),
                kind: Some(QueueKind::Prompt),
                source: Some(QueueSource::User),
                message_ids: vec![],
                snippet: Some("hi".into()),
                telemetry_stop_seen: false,
                saw_interrupt_hook: false,
                phase: CancelPhase::WaitingEnd {
                    second_key_due: None,
                },
            },
        );
        f.cancels.dirty_input.insert(id.clone(), Some("hi".into()));
        f.cancels.retain_attachments(&id, "q-1");
        f.cancels.carried_on_cancel.insert(
            (id.clone(), "q-1".into()),
            vec![CarriedTurn {
                item_id: "q-0".into(),
                source: QueueSource::Agent,
                message_ids: vec!["m-1".into()],
            }],
        );

        f.handle(EngineCommand::StopTemp(id.clone()));
        assert!(!f.cancels.is_pending(&id));
        assert!(!f.cancels.has_dirty_input(&id));
        assert!(!f.cancels.is_retained(&id, "q-1"));
        assert!(!f
            .cancels
            .carried_on_cancel
            .contains_key(&(id, "q-1".into())));
        f.close();
        let _ = std::fs::remove_dir_all(&p);
    }

    #[test]
    fn close_drains_inflight_teardown_and_worktree() {
        let mut ver = Command::new("git");
        ver.arg("--version").stdin(std::process::Stdio::null());
        crate::hide_console(&mut ver);
        if !ver.output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let p = temp_dir("close-drain");
        let run_git = |args: &[&str]| {
            let mut cmd = Command::new("git");
            cmd.arg("-C")
                .arg(&p)
                .args(args)
                .stdin(std::process::Stdio::null());
            crate::hide_console(&mut cmd);
            let out = cmd.output().unwrap();
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run_git(&["init", "-q"]);
        std::fs::write(p.join("a.txt"), "a").unwrap();
        run_git(&["add", "-A"]);
        run_git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "init",
        ]);

        let (mut f, _) = open_floor(&p, false, Duration::from_secs(2));
        let info = f
            .start_temp(&spawn_req(&p, "t-close", true), "lead")
            .unwrap();
        let id = info["tempId"].as_str().unwrap().to_owned();
        assert!(f.layout.worktree(&id).is_dir());

        let hold = Arc::new(AtomicBool::new(true));
        f.teardowns.test_exit_holds.insert(id.clone(), hold.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            hold.store(false, Ordering::Release);
        });

        f.handle(EngineCommand::StopTemp(id.clone()));
        assert!(f.teardowns.is_tearing_down(&id));
        f.close();
        assert!(!f.teardowns.is_tearing_down(&id));
        assert!(!f.layout.worktree(&id).exists());
        assert!(!f.layout.agent(&id).dir().exists());
        assert!(f.registry.get(&id).is_none());
        assert!(am_core::eventlog::read_all(&f.layout)
            .unwrap()
            .iter()
            .any(|e| e.kind == EventKind::TempDone && e.agent.as_deref() == Some(id.as_str())));
        let _ = std::fs::remove_dir_all(&p);
    }

    #[cfg(feature = "media")]
    #[test]
    fn assist_restart_and_backup_defer_until_old_assistant_teardown_finishes() {
        let p = temp_dir("assist-defer");
        let (mut f, _) = open_floor(&p, false, Duration::from_secs(2));
        let mdir = p.join("meetings").join("m1");
        std::fs::create_dir_all(&mdir).unwrap();
        f.assist.run = Some(crate::assist::Run::new_for_test(
            "m1",
            mdir,
            am_core::assist::AssistSettings {
                backup_provider: Some("claude2".into()),
                backup_model: Some("backup-m".into()),
                ..Default::default()
            },
        ));
        f.assist_start_agent("claude".into(), "m1".into(), false);
        assert_eq!(f.assist.agent(), Some("meeting-assistant"));

        // Hold exit for 250 ms while requesting assist_restart.
        let hold = Arc::new(AtomicBool::new(true));
        f.teardowns
            .test_exit_holds
            .insert("meeting-assistant".into(), hold.clone());
        let hold_rel = hold.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            hold_rel.store(false, Ordering::Release);
        });

        f.assist_restart();
        assert!(f.teardowns.has_assist());
        assert!(f.assist.pending_start.is_some());
        assert!(f.assist.agent().is_none());
        assert!(f.assist_owns_agent("meeting-assistant"));

        // Tick until the old assistant finishes tearing down and pending_start launches the new one.
        let start = Instant::now();
        while (f.teardowns.has_assist() || f.assist.pending_start.is_some())
            && start.elapsed() < Duration::from_secs(2)
        {
            f.teardown_tick();
            if !f.teardowns.has_assist() {
                if let Some((prov, model, again)) = f.assist.pending_start.take() {
                    f.assist_start_agent(prov, model, again);
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            f.assist.agent(),
            Some("meeting-assistant"),
            "new assistant must reuse meeting-assistant cleanly without colliding"
        );
        assert!(f.registry.get("meeting-assistant-2").is_none());

        // Trigger usage-limit stall -> switches to backup provider, again waiting cleanly on teardown.
        let hold2 = Arc::new(AtomicBool::new(true));
        f.teardowns
            .test_exit_holds
            .insert("meeting-assistant".into(), hold2.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            hold2.store(false, Ordering::Release);
        });
        f.assist_stall(
            am_core::assist::StallReason::UsageLimit,
            Some("limit".into()),
            None,
            false,
        );
        assert!(f.teardowns.has_assist());
        assert!(f.assist.pending_start.is_some());
        let start2 = Instant::now();
        while (f.teardowns.has_assist() || f.assist.pending_start.is_some())
            && start2.elapsed() < Duration::from_secs(2)
        {
            f.teardown_tick();
            if !f.teardowns.has_assist() {
                if let Some((prov, model, again)) = f.assist.pending_start.take() {
                    f.assist_start_agent(prov, model, again);
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(f.assist.agent(), Some("meeting-assistant"));
        assert_eq!(
            f.registry.get("meeting-assistant").unwrap().provider,
            "claude2"
        );
        f.close();
        let _ = std::fs::remove_dir_all(&p);
    }
}
