//! Agent requests: the orchestrator clears, restarts, starts or creates non-temp agents by
//! writing JSON into its own `agents/lead/agent-requests/` folder. The floor-root folder is NOT
//! scanned: every agent can write there (`--add-dir <floor root>`), so honouring it would let any
//! agent clear or create its peers.

use crate::api::HandoffTarget;
use crate::floor::Floor;
use am_core::agentreq::{AgentAction, AgentRequest};
use am_core::layout::LEAD_ID;
use am_core::message;
use am_core::registry::{NewAgent, PermissionMode};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

impl Floor {
    fn agent_request_dirs(&self) -> Vec<(PathBuf, PathBuf, PathBuf)> {
        let l = &self.layout;
        let mut v = vec![];
        if self.registry.get(LEAD_ID).is_some() {
            let a = l.agent(LEAD_ID);
            v.push((
                a.agent_requests(),
                a.agent_requests_done(),
                a.agent_requests_failed(),
            ));
        }
        v
    }

    pub(crate) fn scan_agent_requests(&mut self) {
        self.assist_refuse_agent_requests();
        for (dir, done, failed) in self.agent_request_dirs() {
            for path in message::json_files(&dir) {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let req = match AgentRequest::parse(&text) {
                    Ok(r) => r,
                    Err(e) => {
                        if file_age(&path) < Duration::from_millis(1500) {
                            continue; // maybe still being written
                        }
                        finish(&path, &failed, &e.to_string());
                        continue;
                    }
                };
                match self.run_agent_request(&req) {
                    Ok(note) => finish(&path, &done, &note),
                    Err(reason) => finish(&path, &failed, &reason),
                }
            }
        }
    }

    /// Find a non-temp-or-temp agent by id or (case-insensitive) display name.
    fn resolve_agent(&self, who: &str) -> Option<String> {
        let who = who.trim();
        self.registry
            .agents
            .iter()
            .find(|a| a.id == who)
            .or_else(|| {
                self.registry
                    .agents
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case(who))
            })
            .map(|a| a.id.clone())
    }

    fn run_agent_request(&mut self, req: &AgentRequest) -> Result<String, String> {
        if req.action == AgentAction::Create {
            let provider = req
                .provider
                .clone()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or_else(|| self.settings.default_provider.clone());
            let new = NewAgent {
                name: req.name.clone().unwrap_or_default(),
                cwd: req.cwd.clone().unwrap_or_default(),
                provider: provider.clone(),
                model: req
                    .model
                    .clone()
                    .filter(|m| !m.trim().is_empty())
                    .unwrap_or_else(|| self.default_model_for(&provider)),
                role: req.role.clone().unwrap_or_default(),
                goal: req.goal.clone().unwrap_or_default(),
                permission_mode: self
                    .registry
                    .get(LEAD_ID)
                    .map(|p| p.permission_mode)
                    .unwrap_or(PermissionMode::Ask),
                command: self.request_command(req.command.as_ref(), None, "create"),
                skip_permissions: self.request_skip(req.skip_permissions, None, "create"),
                ..Default::default()
            };
            let rec = self
                .registry
                .add(&self.layout, new)
                .map_err(|e| e.to_string())?;
            self.ensure_runtime(&rec.id);
            self.start_session(&rec.id, None);
            if let Some(why) = self.refused_note(&rec.id) {
                return Ok(format!(
                    "created agent `{}`, not started yet: {why}",
                    rec.id
                ));
            }
            return Ok(format!("created agent `{}`", rec.id));
        }
        let who = req.agent.clone().unwrap_or_default();
        let id = self
            .resolve_agent(&who)
            .ok_or_else(|| format!("no agent `{who}`"))?;
        if id == LEAD_ID {
            if req.action == AgentAction::Handoff {
                return Err(
                    "the orchestrator cannot be handed off via agent-requests; only the user switches lead"
                        .into(),
                );
            }
            return Err("the orchestrator cannot be targeted by its own requests".into());
        }
        let rec = self.registry.get(&id).cloned().unwrap();
        let alive = self.rts.get(&id).is_some_and(|r| r.alive());
        match req.action {
            AgentAction::Clear => {
                if rec.archived {
                    return Err(format!("`{id}` is archived; start it first"));
                }
                self.handle(crate::api::EngineCommand::ClearAgent(id.clone()));
                Ok(format!("clearing `{id}`"))
            }
            AgentAction::Restart => {
                if let Some(to) = &rec.handed_off_to {
                    return Err(format!(
                        "`{id}` was handed off to `{to}`; starting it requires user confirmation (ClearHandedOffAndStart) before clearing the handed-off mark"
                    ));
                }
                if rec.archived {
                    return Err(format!("`{id}` is archived; start it first"));
                }
                self.handle(crate::api::EngineCommand::RestartAgent(id.clone()));
                Ok(format!("restarted `{id}`"))
            }
            AgentAction::Start => {
                if let Some(to) = &rec.handed_off_to {
                    return Err(format!(
                        "`{id}` was handed off to `{to}`; starting it requires user confirmation (ClearHandedOffAndStart) before clearing the handed-off mark"
                    ));
                }
                if rec.archived {
                    if self.stops.has_finalize_remove(&id) {
                        return Err(format!("`{id}` is being removed"));
                    }
                    self.handle(crate::api::EngineCommand::RestoreAgent(id.clone()));
                    Ok(format!("restored and started `{id}`"))
                } else if self.stops.is_stopping(&id) {
                    Err(format!(
                        "`{id}` is currently stopping; retry once it has stopped"
                    ))
                } else if alive {
                    Err(format!("`{id}` is already running"))
                } else if self.is_agent_sleeping(&id) {
                    let started = self.wake_agent_for_request(&id);
                    match self.refused_note(&id) {
                        Some(why) => Err(format!("`{id}` was not started: {why}")),
                        None if !started => {
                            let reason = self
                                .sleep
                                .wake_failed
                                .get(&id)
                                .cloned()
                                .or_else(|| {
                                    self.rts.get(&id).and_then(|r| {
                                        r.not_logged_in.clone().or_else(|| r.start_error.clone())
                                    })
                                })
                                .unwrap_or_else(|| "start failed".into());
                            Err(format!("`{id}` was not started: {reason}"))
                        }
                        None => Ok(format!("woke and started `{id}`")),
                    }
                } else {
                    self.ensure_runtime(&id);
                    self.start_session(&id, None);
                    match self.refused_note(&id) {
                        Some(why) => Err(format!("`{id}` was not started: {why}")),
                        None => Ok(format!("started `{id}`")),
                    }
                }
            }
            AgentAction::Handoff => {
                let target = if let Some(to) = req.to.as_deref().filter(|t| !t.trim().is_empty()) {
                    let tid = self
                        .resolve_agent(to)
                        .ok_or_else(|| format!("no target agent `{to}`"))?;
                    HandoffTarget::Existing(tid)
                } else {
                    let provider = req
                        .provider
                        .clone()
                        .filter(|p| !p.trim().is_empty())
                        .unwrap_or_else(|| self.settings.default_provider.clone());
                    let new = NewAgent {
                        name: req.name.clone().unwrap_or_default(),
                        cwd: req.cwd.clone().unwrap_or_default(),
                        provider: provider.clone(),
                        model: req
                            .model
                            .clone()
                            .filter(|m| !m.trim().is_empty())
                            .unwrap_or_else(|| self.default_model_for(&provider)),
                        role: req.role.clone().unwrap_or_default(),
                        goal: req.goal.clone().unwrap_or_default(),
                        permission_mode: self
                            .registry
                            .get(LEAD_ID)
                            .map(|p| p.permission_mode)
                            .unwrap_or(PermissionMode::Ask),
                        command: self.request_command(req.command.as_ref(), None, "handoff"),
                        skip_permissions: self.request_skip(req.skip_permissions, None, "handoff"),
                        ..Default::default()
                    };
                    HandoffTarget::New(new)
                };
                self.handoff_worker(
                    &id,
                    target,
                    req.carry_queue,
                    req.carry_cards,
                    req.summarize,
                    req.note.as_deref().unwrap_or(""),
                )?;
                Ok(format!("handed off `{id}`"))
            }
            AgentAction::Create => unreachable!(),
        }
    }
}

impl Floor {
    /// The reason when the agent's start was just refused by a usage limit (it starts by itself
    /// once the limit lets it).
    fn refused_note(&self, id: &str) -> Option<String> {
        if !self.limits.refused.contains_key(id) {
            return None;
        }
        self.rts
            .get(id)
            .and_then(|r| r.start_error.clone())
            .map(|e| format!("{e}; it starts by itself after the reset"))
    }
}

/// Move a handled request into `.done` or `.failed` and leave a note next to it.
fn finish(path: &Path, dest: &Path, note: &str) {
    let name = path.file_name().map(|n| n.to_owned()).unwrap_or_default();
    crate::applog::warn_err(
        "router.file",
        "move a handled agent request",
        message::move_file(path, &dest.join(&name)),
    );
    let mut n = name.to_string_lossy().into_owned();
    n.push_str(".note.txt");
    crate::applog::warn_err(
        "router.file",
        "write the agent request note",
        am_core::fsutil::atomic_write(&dest.join(n), note.as_bytes()),
    );
}

fn file_age(p: &Path) -> Duration {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .unwrap_or(Duration::from_secs(3600))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{EngineConfig, EngineEvent};
    use crate::floor::EventSink;
    use am_core::registry::NewAgent;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    fn test_floor(name: &str) -> (Floor, PathBuf) {
        let p = std::env::temp_dir().join(format!("am-agreq-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        let floor_dir = p.join(".agentmonitor");
        std::fs::create_dir_all(&floor_dir).unwrap();
        let shell = if cfg!(windows) { "cmd.exe" } else { "sh" };
        let settings = serde_json::json!({
            "leadProvider": "fake",
            "leadModel": "m",
            "defaultProvider": "fake",
            "defaultTempModel": "m",
            "providerCommands": { "fake": shell }
        });
        std::fs::write(floor_dir.join("settings.json"), settings.to_string()).unwrap();
        let cfg = EngineConfig {
            start_sessions: true,
            scan_every: 1,
            poll_limits: false,
            trust_folders: false,
            ..EngineConfig::default()
        };
        let sink: EventSink = Arc::new(|_e: crate::api::FloorEvent| {});
        let f = Floor::open(
            "f1".into(),
            p.clone(),
            cfg,
            sink,
            Arc::new(Mutex::new(HashMap::new())),
            Arc::default(),
            true,
        )
        .unwrap();
        (f, p)
    }

    #[test]
    fn s4_start_request_while_stopping_fails_instead_of_marking_done_and_wakes_sleeping() {
        let (mut f, p) = test_floor("s4");
        f.handle(crate::api::EngineCommand::CreateAgent(NewAgent {
            name: "Ann".into(),
            cwd: p.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "dev".into(),
            goal: "code".into(),
            ..Default::default()
        }));
        assert!(f.rts.get("ann").is_some_and(|r| r.alive()));

        // Hold exit while stopping ann, then drop an agent-request "start".
        let hold = f.stops.hold_exit_for_test("ann");
        f.stop_session_async("ann", crate::stop::AfterStop::None);
        assert!(f.stops.is_stopping("ann"));

        let req_dir = f.layout.agent(LEAD_ID).agent_requests();
        std::fs::create_dir_all(&req_dir).unwrap();
        std::fs::write(
            req_dir.join("start-ann.json"),
            r#"{"action":"start","agent":"ann"}"#,
        )
        .unwrap();
        f.scan_agent_requests();
        assert!(
            f.layout
                .agent(LEAD_ID)
                .agent_requests_failed()
                .join("start-ann.json")
                .exists(),
            "start request while stopping must move to .failed"
        );
        assert!(!f
            .layout
            .agent(LEAD_ID)
            .agent_requests_done()
            .join("start-ann.json")
            .exists());

        hold.store(false, std::sync::atomic::Ordering::Release);
        while f.stops.is_stopping("ann") {
            f.tick();
            std::thread::sleep(Duration::from_millis(20));
        }

        // Now mark ann sleeping and issue a start request -> wakes ann and moves to .done.
        f.registry
            .set_sleeping(&f.layout, "ann", true, Some("2026-12-20T00:00:00Z".into()))
            .unwrap();
        std::fs::write(
            req_dir.join("wake-ann.json"),
            r#"{"action":"start","agent":"ann"}"#,
        )
        .unwrap();
        f.scan_agent_requests();
        assert!(
            f.layout
                .agent(LEAD_ID)
                .agent_requests_done()
                .join("wake-ann.json")
                .exists(),
            "start request on sleeping worker must wake it and move to .done"
        );
        assert!(!f.registry.get("ann").unwrap().sleeping);
        assert!(f.rts.get("ann").is_some_and(|r| r.alive()));

        let _ = EngineEvent::Closed;
        f.close();
        let _ = std::fs::remove_dir_all(&p);
    }

    #[test]
    fn s6_start_and_restart_requests_refuse_handed_off_worker() {
        let (mut f, p) = test_floor("s6");
        f.handle(crate::api::EngineCommand::CreateAgent(NewAgent {
            name: "Ann".into(),
            cwd: p.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "dev".into(),
            goal: "code".into(),
            ..Default::default()
        }));
        f.handle(crate::api::EngineCommand::CreateAgent(NewAgent {
            name: "Bob".into(),
            cwd: p.clone(),
            provider: "fake".into(),
            model: "m".into(),
            role: "dev".into(),
            goal: "code".into(),
            ..Default::default()
        }));
        assert!(f.rts.get("ann").is_some_and(|r| r.alive()));

        f.stop_session_async("ann", crate::stop::AfterStop::None);
        while f.stops.is_stopping("ann") {
            f.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
        f.registry
            .set_handed_off(
                &f.layout,
                "ann",
                Some("bob".into()),
                Some("2026-12-21T00:00:00Z".into()),
            )
            .unwrap();

        let req_dir = f.layout.agent(LEAD_ID).agent_requests();
        std::fs::create_dir_all(&req_dir).unwrap();
        std::fs::write(
            req_dir.join("start-ho.json"),
            r#"{"action":"start","agent":"ann"}"#,
        )
        .unwrap();
        std::fs::write(
            req_dir.join("restart-ho.json"),
            r#"{"action":"restart","agent":"ann"}"#,
        )
        .unwrap();
        f.scan_agent_requests();

        let failed_dir = f.layout.agent(LEAD_ID).agent_requests_failed();
        let done_dir = f.layout.agent(LEAD_ID).agent_requests_done();
        assert!(failed_dir.join("start-ho.json").is_file());
        assert!(failed_dir.join("restart-ho.json").is_file());
        assert!(!done_dir.join("start-ho.json").exists());
        assert!(!done_dir.join("restart-ho.json").exists());

        let start_note =
            std::fs::read_to_string(failed_dir.join("start-ho.json.note.txt")).unwrap();
        let restart_note =
            std::fs::read_to_string(failed_dir.join("restart-ho.json.note.txt")).unwrap();
        assert!(
            start_note.contains("ClearHandedOffAndStart"),
            "{start_note}"
        );
        assert!(
            restart_note.contains("ClearHandedOffAndStart"),
            "{restart_note}"
        );
        assert_eq!(
            f.registry.get("ann").unwrap().handed_off_to.as_deref(),
            Some("bob")
        );
        assert!(!f.rts.get("ann").is_some_and(|r| r.alive()));

        f.close();
        let _ = std::fs::remove_dir_all(&p);
    }
}
