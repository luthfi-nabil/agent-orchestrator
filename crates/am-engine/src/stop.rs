//! Non-blocking ordinary agent stop across engine ticks (M23b-B02, `docs/plan-m23b-d.md`
//! section 2.2, M23b.1a–b).
//!
//! Ordinary stops (`ArchiveAgent`, `RemoveAgent`, `RestartAgent`, `StartFreshAgent`, `edit_agent`,
//! `BreakerLevel::Stop`, `clear.rs` restart-clear, `poll_brief_tests`, `Floor::close`) kill the
//! child process tree off-thread using [`Floor::stop_session_for_teardown`] and poll exit across
//! `Floor::tick()` calls up to [`EngineConfig::stop_exit_timeout`]. Temps continue using
//! [`crate::teardown::Teardowns`].

use crate::floor::Floor;
use am_core::eventlog::EventKind;
use am_core::queue::PauseKind;
use am_term::PtySession;
use serde_json::json;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(test)]
use std::collections::HashMap;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};

/// Follow-up work executed once an ordinary stop finishes exiting.
pub(crate) enum AfterStop {
    None,
    /// Restart / edit-restart / StartFresh / Clear-restart after the old process tree exits.
    StartSession {
        boot: Option<String>,
        forget_session: bool,
        apply_lead_defaults: bool,
        clear_breaker_and_budget: bool,
        clear_session_missing: bool,
        mark_clear_brief_wait: bool,
        spawn_log_event: Option<&'static str>,
    },
    /// Finish removing an agent once its process has exited (avoids Windows dir lock).
    FinalizeRemove {
        log_remove: bool,
    },
    /// M23d hook: resume a pending handoff once the source agent's process has exited.
    ResumeHandoff {
        handoff_id: String,
    },
}

struct StopJob {
    id: String,
    session: Option<Arc<PtySession>>,
    kill_done: Option<Receiver<()>>,
    deadline: Instant,
    after: AfterStop,
}

/// Per-floor non-blocking ordinary agent stop state, held by [`Floor`].
#[derive(Default)]
pub(crate) struct PendingStops {
    jobs: Vec<StopJob>,
    #[cfg(test)]
    test_exit_holds: HashMap<String, Arc<AtomicBool>>,
}

impl PendingStops {
    pub(crate) fn is_stopping(&self, id: &str) -> bool {
        self.jobs.iter().any(|j| j.id == id)
    }

    pub(crate) fn has_start_session(&self, id: &str) -> bool {
        self.jobs
            .iter()
            .any(|j| j.id == id && matches!(j.after, AfterStop::StartSession { .. }))
    }

    /// True while a permanent removal (`FinalizeRemove`) is waiting for exit (M23b S2).
    pub(crate) fn has_finalize_remove(&self, id: &str) -> bool {
        self.jobs
            .iter()
            .any(|j| j.id == id && matches!(j.after, AfterStop::FinalizeRemove { .. }))
    }

    #[cfg(test)]
    pub(crate) fn hold_exit_for_test(&mut self, id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(true));
        self.test_exit_holds.insert(id.to_owned(), flag.clone());
        flag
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
}

impl Floor {
    /// Stop ordinary agent `id` without blocking the engine thread, running `after` once its
    /// process tree exits (or immediately if no live process is running).
    ///
    /// If `id` is already stopping, updates its follow-up action without spawning a duplicate
    /// killer thread.
    pub(crate) fn stop_session_async(&mut self, id: &str, after: AfterStop) {
        if let Some(job) = self.stops.jobs.iter_mut().find(|j| j.id == id) {
            job.after = merge_after_stop(std::mem::replace(&mut job.after, AfterStop::None), after);
            return;
        }
        let (session, kill_done) = self.stop_session_for_teardown(id);
        if !matches!(after, AfterStop::FinalizeRemove { .. }) && self.rts.contains_key(id) {
            self.qdirty.insert(id.to_owned());
        }
        let needs_exit_wait =
            (session.is_some() && kill_done.is_some()) || self.stops.is_exit_held(id);
        if needs_exit_wait {
            self.stops.jobs.push(StopJob {
                id: id.to_owned(),
                session,
                kill_done,
                deadline: Instant::now() + self.cfg.stop_exit_timeout,
                after,
            });
            return;
        }
        self.execute_after_stop(id, after);
    }

    /// Drive all in-flight ordinary stops one non-blocking tick.
    pub(crate) fn stop_tick(&mut self) {
        if self.stops.jobs.is_empty() {
            return;
        }
        let ids: Vec<String> = self.stops.jobs.iter().map(|j| j.id.clone()).collect();
        for id in ids {
            let _ = self.step_stop_job(&id, false);
        }
    }

    /// Drain in-flight ordinary stops on `Floor::close` (bounded wait only on close/shutdown).
    pub(crate) fn drain_stops_on_close(&mut self) {
        if self.stops.jobs.is_empty() {
            return;
        }
        let max_wait = self.cfg.stop_exit_timeout + Duration::from_secs(1);
        let overall_deadline = Instant::now() + max_wait;
        while !self.stops.jobs.is_empty() && Instant::now() < overall_deadline {
            let mut progressed = false;
            let ids: Vec<String> = self.stops.jobs.iter().map(|j| j.id.clone()).collect();
            for id in ids {
                if self.step_stop_job(&id, true) {
                    progressed = true;
                }
            }
            if !self.stops.jobs.is_empty() && !progressed {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let remaining = std::mem::take(&mut self.stops.jobs);
        for job in remaining {
            if let AfterStop::FinalizeRemove { log_remove } = job.after {
                self.finalize_remove_agent(&job.id, log_remove);
            }
        }
    }

    fn step_stop_job(&mut self, id: &str, shutdown: bool) -> bool {
        let Some(pos) = self.stops.jobs.iter().position(|j| j.id == id) else {
            return false;
        };
        let held = self.stops.is_exit_held(id);
        let (timed_out, exited) = {
            let job = &self.stops.jobs[pos];
            let timed_out = Instant::now() >= job.deadline;
            let exited = if held {
                false
            } else {
                let kill_finished = job.kill_done.as_ref().is_none_or(|rx| match rx.try_recv() {
                    Ok(()) | Err(TryRecvError::Disconnected) => true,
                    Err(TryRecvError::Empty) => false,
                });
                let proc_exited = job
                    .session
                    .as_ref()
                    .is_none_or(|s| s.is_exited() && s.job_process_count().is_none_or(|c| c == 0));
                kill_finished || proc_exited
            };
            (timed_out, exited)
        };
        if !exited && !timed_out {
            return false;
        }
        let job = self.stops.jobs.remove(pos);
        if timed_out && !exited && !shutdown {
            self.fault(
                "stop.exit_timeout",
                Some(&job.id),
                format!(
                    "agent {} did not exit within {} s; continuing",
                    job.id,
                    self.cfg.stop_exit_timeout.as_secs()
                ),
            );
        }
        if shutdown {
            if let AfterStop::FinalizeRemove { log_remove } = job.after {
                self.finalize_remove_agent(&job.id, log_remove);
            }
        } else {
            self.execute_after_stop(&job.id, job.after);
        }
        true
    }

    fn execute_after_stop(&mut self, id: &str, after: AfterStop) {
        match after {
            AfterStop::None => {}
            AfterStop::StartSession {
                boot,
                forget_session,
                apply_lead_defaults,
                clear_breaker_and_budget,
                clear_session_missing,
                mark_clear_brief_wait,
                spawn_log_event,
            } => {
                if self.registry.get(id).is_none_or(|r| r.archived) {
                    return;
                }
                if apply_lead_defaults && id == am_core::layout::LEAD_ID {
                    self.apply_lead_defaults();
                }
                if clear_breaker_and_budget {
                    self.pause_remove(id, PauseKind::BreakerStop);
                    self.reset_budget_counter(id);
                }
                if forget_session && !self.forget_session(id) {
                    return;
                }
                if clear_session_missing {
                    self.ensure_runtime(id);
                    if let Some(rt) = self.rts.get_mut(id) {
                        rt.session_missing = false;
                    }
                }
                if let Some(ev) = spawn_log_event {
                    self.log(EventKind::Spawn, Some(id), json!({ "event": ev }));
                }
                self.start_session(id, boot);
                if mark_clear_brief_wait {
                    if let Some(rt) = self.rts.get_mut(id) {
                        rt.clear_brief_wait = 1;
                    }
                }
            }
            AfterStop::FinalizeRemove { log_remove } => {
                self.finalize_remove_agent(id, log_remove);
            }
            AfterStop::ResumeHandoff { handoff_id } => {
                self.resume_handoff_after_stop(id, &handoff_id);
            }
        }
    }

    pub(crate) fn finalize_remove_agent(&mut self, id: &str, log_remove: bool) {
        if let Err(e) = self.registry.remove(&self.layout, id) {
            if log_remove {
                self.fault(
                    "floor.agent_remove",
                    Some(id),
                    format!("cannot remove {id}: {e}"),
                );
            }
            return;
        }
        if let Some(rt) = self.rts.remove(id) {
            let open = rt.queue.open_count();
            if log_remove && open > 0 {
                self.log(
                    EventKind::QueueCancel,
                    Some(id),
                    json!({ "dropped": open, "why": "agent removed" }),
                );
            }
        }
        self.qdirty.remove(id);
        self.cancels.remove_agent(id);
        self.index_drop_agent(id);
        self.terminals.lock().unwrap().remove(id);
        self.activity.watched.remove(id);
        self.breaker.reset_agent(id);
        self.limits.refused.remove(id);
        self.budgets.file.agent_limits.remove(id);
        self.budgets.file.resume_overrides.remove(id);
        self.budgets.dirty = true;
        self.flush_budgets(true);
        self.board.forget_telemetry_offset(id);
        self.prd_remove_agent(id);
        self.sleep.remove_agent(id);
        let dir = self.layout.agent(id).dir().to_path_buf();
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            if log_remove && e.kind() != std::io::ErrorKind::NotFound {
                self.fault(
                    "floor.agent_remove",
                    Some(id),
                    format!("removed {id} from the floor but its folder could not be deleted: {e}"),
                );
            }
        }
        if log_remove {
            self.log(EventKind::Remove, Some(id), json!({}));
        }
        self.emit_view(true);
    }
}

/// Merge consecutive `AfterStop` transitions while a stop is in flight (`M23b` S2 & S3).
fn merge_after_stop(prev: AfterStop, next: AfterStop) -> AfterStop {
    if matches!(prev, AfterStop::FinalizeRemove { .. }) {
        return prev;
    }
    match (prev, next) {
        (
            AfterStop::StartSession {
                forget_session: pf,
                apply_lead_defaults: pl,
                clear_breaker_and_budget: pb,
                clear_session_missing: pc,
                mark_clear_brief_wait: pm,
                spawn_log_event: pe,
                ..
            },
            AfterStop::StartSession {
                boot,
                forget_session: nf,
                apply_lead_defaults: nl,
                clear_breaker_and_budget: nb,
                clear_session_missing: nc,
                mark_clear_brief_wait: nm,
                spawn_log_event: ne,
            },
        ) => AfterStop::StartSession {
            boot,
            forget_session: pf || nf,
            apply_lead_defaults: pl || nl,
            clear_breaker_and_budget: pb || nb,
            clear_session_missing: pc || nc,
            mark_clear_brief_wait: pm || nm,
            spawn_log_event: ne.or(pe),
        },
        (_, other) => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ClearStage, ComposerEvent, EngineCommand, EngineConfig, EngineEvent};
    use crate::floor::EventSink;
    use am_core::eventlog;
    use am_core::queue::{QueueItem, QueueSource};
    use am_core::registry::NewAgent;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicU64;
    use std::sync::Mutex;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "am-stop-{name}-{}-{}",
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
        stop_timeout: Duration,
    ) -> (Floor, Arc<Mutex<Vec<EngineEvent>>>) {
        let floor_dir = p.join(".agentmonitor");
        std::fs::create_dir_all(&floor_dir).unwrap();
        let settings = json!({
            "leadProvider": "fake",
            "leadModel": "m",
            "defaultProvider": "fake",
            "defaultTempModel": "m",
            "providerCommands": { "fake": shell_cmd() }
        });
        std::fs::write(floor_dir.join("settings.json"), settings.to_string()).unwrap();
        let cfg = EngineConfig {
            start_sessions,
            scan_every: 1,
            poll_limits: false,
            trust_folders: false,
            stop_exit_timeout: stop_timeout,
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

    #[test]
    fn slow_exit_is_non_blocking_guards_concurrent_ops_and_defers_restart() {
        let p = temp_dir("slow-guard");
        let (mut f, events) = open_floor(&p, true, Duration::from_secs(5));
        assert!(f.rts.get("lead").is_some_and(|r| r.alive()));

        // Hold exit for > 1 s to simulate a slow-exiting child process.
        let hold = f.stops.hold_exit_for_test("lead");
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1100));
            hold.store(false, Ordering::Release);
        });

        let spawn_count_before = eventlog::read_all(&f.layout)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == EventKind::Spawn && e.agent.as_deref() == Some("lead"))
            .count();

        let t0 = Instant::now();
        f.handle(EngineCommand::RestartAgent("lead".into()));
        assert!(
            t0.elapsed() < Duration::from_millis(200),
            "RestartAgent blocked for {:?}",
            t0.elapsed()
        );
        assert!(f.stops.is_stopping("lead"));
        assert!(f
            .view()
            .agents
            .iter()
            .any(|a| a.record.id == "lead" && a.stopping));

        // Concurrent guards while stopping:
        // 1. start_session must not spawn a new PTY while stopping.
        f.start_session("lead", None);
        assert!(!f.rts.get("lead").is_some_and(|r| r.alive()));

        // 2. can_deliver must return false even with a queued prompt.
        let _ = f
            .rts
            .get_mut("lead")
            .unwrap()
            .queue
            .add(QueueItem::prompt(QueueSource::User, "hello"));
        assert!(!f.can_deliver("lead"));

        // 3. clear_agent refuses cleanly without queueing summary or deleting session-id.
        f.clear_agent("lead");
        assert!(f.rts.get("lead").unwrap().clear_flow.is_none());
        assert!(events.lock().unwrap().iter().any(|e| matches!(
            e,
            EngineEvent::Clear(c)
                if c.agent == "lead"
                    && c.stage == ClearStage::Done
                    && c.result.as_deref() == Some("agent is stopping")
        )));

        // 4. cancel_turn refuses cleanly while stopping.
        f.cancel_turn("lead");
        assert!(events.lock().unwrap().iter().any(|e| matches!(
            e,
            EngineEvent::Composer(ComposerEvent::CancelRefused { agent, reason })
                if agent == "lead" && reason.contains("stopping")
        )));

        // Tick for ~350 ms while exit is still held: ticks stay < 200 ms and no new Spawn occurs.
        let mid = Instant::now();
        while mid.elapsed() < Duration::from_millis(350) {
            let tick_t0 = Instant::now();
            f.tick();
            assert!(tick_t0.elapsed() < Duration::from_millis(200));
            assert!(f.stops.is_stopping("lead"));
            std::thread::sleep(Duration::from_millis(25));
        }
        let spawn_count_mid = eventlog::read_all(&f.layout)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == EventKind::Spawn && e.agent.as_deref() == Some("lead"))
            .count();
        assert_eq!(
            spawn_count_mid, spawn_count_before,
            "new session must not start while old process is still stopping"
        );

        // Wait for the 1.1 s hold to release and tick until AfterStop::StartSession completes.
        let wait_start = Instant::now();
        while f.stops.is_stopping("lead") && wait_start.elapsed() < Duration::from_secs(4) {
            f.tick();
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(!f.stops.is_stopping("lead"));
        assert!(f
            .view()
            .agents
            .iter()
            .any(|a| a.record.id == "lead" && !a.stopping && a.running));
        let spawn_count_after = eventlog::read_all(&f.layout)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == EventKind::Spawn && e.agent.as_deref() == Some("lead"))
            .count();
        assert_eq!(spawn_count_after, spawn_count_before + 1);
        f.close();
    }

    #[test]
    fn stop_exit_timeout_emits_fault_and_continues() {
        let p = temp_dir("timeout");
        let (mut f, events) = open_floor(&p, false, Duration::from_millis(120));
        let _hold = f.stops.hold_exit_for_test("lead");

        f.handle(EngineCommand::RestartAgent("lead".into()));
        assert!(f.stops.is_stopping("lead"));

        let wait = Instant::now();
        while f.stops.is_stopping("lead") && wait.elapsed() < Duration::from_secs(2) {
            f.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!f.stops.is_stopping("lead"));
        assert!(events.lock().unwrap().iter().any(|e| matches!(
            e,
            EngineEvent::Fault(fault) if fault.code == "stop.exit_timeout" && fault.agent.as_deref() == Some("lead")
        )));
        f.close();
    }

    #[test]
    fn archive_then_remove_while_stopping_waits_for_exit_before_deleting_dir() {
        let p = temp_dir("remove-defer");
        let (mut f, _) = open_floor(&p, false, Duration::from_secs(3));
        f.handle(EngineCommand::CreateAgent(NewAgent {
            name: "Ann".into(),
            cwd: p.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "dev".into(),
            goal: "code".into(),
            ..Default::default()
        }));
        let hold = f.stops.hold_exit_for_test("ann");
        let hold_rel = hold.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            hold_rel.store(false, Ordering::Release);
        });

        f.handle(EngineCommand::ArchiveAgent("ann".into()));
        assert!(f.stops.is_stopping("ann"));
        f.handle(EngineCommand::RemoveAgent("ann".into()));
        assert!(
            f.registry.get("ann").is_some(),
            "record/dir kept until process exits"
        );
        assert!(f.layout.agent("ann").dir().exists());

        let wait = Instant::now();
        while f.stops.is_stopping("ann") && wait.elapsed() < Duration::from_secs(2) {
            f.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!f.stops.is_stopping("ann"));
        assert!(f.registry.get("ann").is_none());
        assert!(!f.layout.agent("ann").dir().exists());
        f.close();
    }

    #[test]
    fn close_drains_pending_stops_without_starting_deferred_session() {
        let p = temp_dir("close-drain");
        let (mut f, _) = open_floor(&p, false, Duration::from_secs(2));
        let hold = f.stops.hold_exit_for_test("lead");
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(180));
            hold.store(false, Ordering::Release);
        });

        f.handle(EngineCommand::RestartAgent("lead".into()));
        assert!(f.stops.is_stopping("lead"));
        assert!(f.stops.has_start_session("lead"));

        let t0 = Instant::now();
        f.close();
        assert!(t0.elapsed() >= Duration::from_millis(120));
        assert!(t0.elapsed() < Duration::from_secs(2));
        assert!(!f.stops.is_stopping("lead"));
        assert!(!f.rts.get("lead").is_some_and(|r| r.alive()));
    }

    /// M23b S1: editing a launch-affecting field while an agent is stopping from `AfterStop::None`
    /// (e.g. sleep or BreakerStop) must NOT resurrect it with `AfterStop::StartSession`.
    #[test]
    fn s1_edit_agent_during_non_restart_stop_does_not_restart() {
        let p = temp_dir("s1-edit-none");
        let (mut f, _) = open_floor(&p, true, Duration::from_secs(5));
        f.handle(EngineCommand::CreateAgent(NewAgent {
            name: "Ann".into(),
            cwd: p.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "dev".into(),
            goal: "code".into(),
            ..Default::default()
        }));
        assert!(f.rts.get("ann").is_some_and(|r| r.alive()));

        let hold = f.stops.hold_exit_for_test("ann");
        f.stop_session_async("ann", AfterStop::None);
        assert!(f.stops.is_stopping("ann"));
        assert!(!f.stops.has_start_session("ann"));

        f.handle(EngineCommand::EditAgent {
            id: "ann".into(),
            patch: am_core::registry::AgentPatch {
                model: Some("m2".into()),
                ..Default::default()
            },
        });
        assert!(
            !f.stops.has_start_session("ann"),
            "edit during AfterStop::None must not schedule StartSession"
        );

        hold.store(false, Ordering::Release);
        let wait = Instant::now();
        while f.stops.is_stopping("ann") && wait.elapsed() < Duration::from_secs(2) {
            f.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!f.rts.get("ann").is_some_and(|r| r.alive()));
        f.close();
    }

    /// M23b S2: `RestoreAgent` and duplicate `RemoveAgent` are refused while `FinalizeRemove` is pending.
    #[test]
    fn s2_restore_and_duplicate_remove_refused_while_finalize_remove_pending() {
        let p = temp_dir("s2-finalize-remove");
        let (mut f, events) = open_floor(&p, false, Duration::from_secs(5));
        f.handle(EngineCommand::CreateAgent(NewAgent {
            name: "Ann".into(),
            cwd: p.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "dev".into(),
            goal: "code".into(),
            ..Default::default()
        }));

        let hold = f.stops.hold_exit_for_test("ann");
        f.handle(EngineCommand::ArchiveAgent("ann".into()));
        f.handle(EngineCommand::RemoveAgent("ann".into()));
        assert!(f.stops.has_finalize_remove("ann"));

        f.handle(EngineCommand::RestoreAgent("ann".into()));
        f.handle(EngineCommand::RemoveAgent("ann".into()));
        assert!(f.registry.get("ann").is_some_and(|r| r.archived));
        assert!(f.stops.has_finalize_remove("ann"));
        {
            let evs = events.lock().unwrap();
            assert!(evs.iter().any(|e| matches!(
                e,
                EngineEvent::Fault(flt) if flt.code == "floor.agent_restore" && flt.agent.as_deref() == Some("ann")
            )));
            assert!(evs.iter().any(|e| matches!(
                e,
                EngineEvent::Fault(flt) if flt.code == "floor.agent_remove" && flt.agent.as_deref() == Some("ann")
            )));
        }

        hold.store(false, Ordering::Release);
        let wait = Instant::now();
        while f.stops.is_stopping("ann") && wait.elapsed() < Duration::from_secs(2) {
            f.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(f.registry.get("ann").is_none());
        f.close();
    }

    /// M23b S3: `EditAgent` arriving while `StartFreshAgent` is stopping preserves `forget_session`
    /// and `clear_session_missing`.
    #[test]
    fn s3_edit_during_start_fresh_preserves_forget_and_clear_session_missing() {
        let p = temp_dir("s3-merge-start");
        let (mut f, _) = open_floor(&p, true, Duration::from_secs(5));
        f.handle(EngineCommand::CreateAgent(NewAgent {
            name: "Ann".into(),
            cwd: p.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "dev".into(),
            goal: "code".into(),
            ..Default::default()
        }));
        let sid = f.session_id_file("ann");
        std::fs::create_dir_all(sid.parent().unwrap()).unwrap();
        std::fs::write(&sid, "old-session-id").unwrap();
        f.rts.get_mut("ann").unwrap().session_missing = true;

        let hold = f.stops.hold_exit_for_test("ann");
        f.handle(EngineCommand::StartFreshAgent("ann".into()));
        assert!(f.stops.has_start_session("ann"));

        // Edit model (not moved) while exit is still held.
        f.handle(EngineCommand::EditAgent {
            id: "ann".into(),
            patch: am_core::registry::AgentPatch {
                model: Some("m2".into()),
                ..Default::default()
            },
        });
        assert!(f.stops.has_start_session("ann"));

        hold.store(false, Ordering::Release);
        let wait = Instant::now();
        while f.stops.is_stopping("ann") && wait.elapsed() < Duration::from_secs(2) {
            f.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !sid.exists(),
            "forget_session must be preserved across merge"
        );
        assert!(!f.rts.get("ann").unwrap().session_missing);
        f.close();
    }
}
