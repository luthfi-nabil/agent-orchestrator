//! Agent requests: the orchestrator clears, restarts, starts or creates non-temp agents by
//! writing JSON into its own `agents/lead/agent-requests/` folder. The floor-root folder is NOT
//! scanned: every agent can write there (`--add-dir <floor root>`), so honouring it would let any
//! agent clear or create its peers.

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
                if rec.archived {
                    return Err(format!("`{id}` is archived; start it first"));
                }
                self.handle(crate::api::EngineCommand::RestartAgent(id.clone()));
                Ok(format!("restarted `{id}`"))
            }
            AgentAction::Start => {
                if rec.archived {
                    self.handle(crate::api::EngineCommand::RestoreAgent(id.clone()));
                    Ok(format!("restored and started `{id}`"))
                } else if alive {
                    Err(format!("`{id}` is already running"))
                } else {
                    self.ensure_runtime(&id);
                    self.start_session(&id, None);
                    match self.refused_note(&id) {
                        Some(why) => Err(format!("`{id}` was not started: {why}")),
                        None => Ok(format!("started `{id}`")),
                    }
                }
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
