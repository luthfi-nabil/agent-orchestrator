//! Temps: spawn-request watcher, switch and cap, worktrees, teardown.

use crate::api::{HeldReason, HeldRequest};
use crate::floor::{now_iso, Floor};
use crate::{git, protocol};
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use am_core::message;
use am_core::registry::{slugify, NewAgent, PermissionMode};
use am_core::spawn::SpawnRequest;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

struct Source {
    /// Agent that asked.
    parent: String,
    dir: PathBuf,
    done: PathBuf,
    failed: PathBuf,
}

impl Floor {
    fn request_sources(&self) -> Vec<Source> {
        let mut v = vec![Source {
            parent: LEAD_ID.to_owned(),
            dir: self.layout.spawn_requests(),
            done: self.layout.spawn_requests_done(),
            failed: self.layout.spawn_requests_failed(),
        }];
        for a in self.registry.agents.iter().filter(|a| !a.archived) {
            let al = self.layout.agent(&a.id);
            v.push(Source {
                parent: a.id.clone(),
                dir: al.spawn_requests(),
                done: al.spawn_requests_done(),
                failed: al.spawn_requests_failed(),
            });
        }
        v
    }

    /// Look at all spawn-request folders: start what is allowed, hold the rest, fail the bad.
    pub(crate) fn scan_spawn_requests(&mut self) {
        let mut held: Vec<HeldRequest> = vec![];
        for src in self.request_sources() {
            for path in message::json_files(&src.dir) {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let req = match SpawnRequest::parse(&text) {
                    Ok(r) => r,
                    Err(e) => {
                        if file_age(&path) < Duration::from_millis(1500) {
                            continue; // maybe still being written
                        }
                        self.fail_request(&src, &path, &e.to_string());
                        continue;
                    }
                };
                let reason = if !self.settings.temps_enabled {
                    Some(HeldReason::TempsOff)
                } else if self.running_temp_count() >= self.settings.max_temps as usize {
                    Some(HeldReason::CapReached)
                } else {
                    None
                };
                if let Some(reason) = reason {
                    held.push(HeldRequest {
                        key: path.to_string_lossy().into_owned(),
                        objective: req.objective.clone(),
                        from: src.parent.clone(),
                        isolate: req.isolate(),
                        requested: file_time_iso(&path),
                        reason,
                    });
                    continue;
                }
                self.run_request(&src, &path, req);
            }
        }
        // A request that just began to wait is logged once.
        let fresh: Vec<HeldRequest> = held
            .iter()
            .filter(|h| !self.held.iter().any(|o| o.key == h.key))
            .cloned()
            .collect();
        for h in fresh {
            self.log(
                am_core::eventlog::EventKind::TempHeld,
                Some(&h.from),
                serde_json::json!({ "objective": h.objective, "reason": format!("{:?}", h.reason) }),
            );
        }
        self.held = held;
    }

    fn run_request(&mut self, src: &Source, path: &Path, req: SpawnRequest) {
        match self.start_temp(&req, &src.parent) {
            Ok(info) => {
                let name = path.file_name().map(|n| n.to_owned()).unwrap_or_default();
                {
                    let res = message::move_file(path, &src.done.join(&name));
                    self.note_err("router.file", None, "file a handled spawn request", res)
                };
                let mut result = name.to_string_lossy().into_owned();
                result.push_str(".result.json");
                {
                    let res = am_core::fsutil::atomic_write_json(&src.done.join(result), &info);
                    self.note_err("router.file", None, "write the spawn result", res)
                };
            }
            Err(reason) => self.fail_request(src, path, &reason),
        }
    }

    fn fail_request(&mut self, src: &Source, path: &Path, reason: &str) {
        let name = path.file_name().map(|n| n.to_owned()).unwrap_or_default();
        {
            let res = message::move_file(path, &src.failed.join(&name));
            self.note_err("router.file", None, "file a failed spawn request", res)
        };
        let mut r = name.to_string_lossy().into_owned();
        r.push_str(".reason.txt");
        {
            let res = am_core::fsutil::atomic_write(&src.failed.join(r), reason.as_bytes());
            self.note_err("router.file", None, "write the spawn failure reason", res)
        };
        self.log(
            EventKind::TempStart,
            Some(&src.parent),
            json!({ "failed": true, "reason": reason }),
        );
    }

    fn unique_temp_id(&self, base: &str) -> String {
        let base = slugify(base);
        if self.registry.get(&base).is_none()
            && base != LEAD_ID
            && !self.layout.agent(&base).dir().exists()
        {
            return base;
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|c| self.registry.get(c).is_none() && !self.layout.agent(c).dir().exists())
            .unwrap()
    }

    /// Create the temp: worktree (if asked and possible), registry entry, session, brief.
    pub(crate) fn start_temp(
        &mut self,
        req: &SpawnRequest,
        parent: &str,
    ) -> Result<serde_json::Value, String> {
        let wanted = req
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "temp".into());
        let id = self.unique_temp_id(&wanted);
        let mut cwd = req.cwd.clone();
        let mut branch: Option<String> = None;
        let mut note: Option<String> = None;
        let mut worktree: Option<git::Worktree> = None;
        if req.isolate() {
            match git::create_worktree(&req.cwd, &self.layout.worktree(&id), &format!("temp/{id}"))
            {
                Ok(wt) => {
                    cwd = wt.path.clone();
                    branch = Some(wt.branch.clone());
                    worktree = Some(wt);
                }
                Err(e) => {
                    note = Some(format!(
                        "not isolated, running in the requested folder: {e}"
                    ))
                }
            }
        }
        // A temp the app starts for the user (the meeting notes) works under the orchestrator's mode.
        let permission = self
            .registry
            .get(if parent == am_core::chat::USER {
                LEAD_ID
            } else {
                parent
            })
            .map(|p| p.permission_mode)
            .unwrap_or(PermissionMode::Ask);
        let new = NewAgent {
            name: req
                .name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| id.clone()),
            cwd,
            provider: req
                .provider
                .clone()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or_else(|| self.settings.default_provider.clone()),
            model: req
                .model
                .clone()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| self.settings.default_temp_model.clone()),
            role: "Temp".into(),
            goal: req.objective.clone(),
            permission_mode: permission,
            is_temp: true,
            parent: Some(parent.to_owned()),
            branch: branch.clone(),
            token_cap: req.token_cap,
            command: self.request_command(req.command.as_ref(), Some(&id), "spawn"),
            allow_api_keys: false,
            skip_permissions: self.request_skip(req.skip_permissions, Some(&id), "spawn"),
            fixed_id: Some(id.clone()),
        };
        let rec = match self.registry.add(&self.layout, new) {
            Ok(r) => r,
            Err(e) => {
                if let Some(wt) = &worktree {
                    {
                        let res = git::finish_worktree(wt);
                        self.note_err("spawner.cleanup", None, "finish a temp worktree", res)
                    };
                }
                return Err(e.to_string());
            }
        };
        if let Some(wt) = &worktree {
            {
                let res = am_core::fsutil::atomic_write_json(
                    &self.layout.agent(&id).dir().join("worktree.json"),
                    &json!({ "repo": wt.repo, "baseCommit": wt.base_commit, "branch": wt.branch, "path": wt.path }),
                );
                self.note_err("router.file", None, "write the temp result", res)
            };
        }
        self.ensure_runtime(&id);
        let prompt = protocol::temp_prompt(
            &self.layout,
            &rec,
            &req.objective,
            parent,
            worktree.is_some(),
        );
        // Board L1: a temp whose model is at its usage limit is not kept: tear it down so it holds
        // no slot under the cap and no worktree, tell the lead, and fail the request with the reason.
        if self.cfg.start_sessions {
            if let Some(why) = self.start_blocked_by_limit(&rec, chrono::Utc::now()) {
                return Err(self.refuse_temp_by_limit(&rec, parent, &why));
            }
        }
        self.start_session(&id, Some(prompt));
        let info = json!({ "tempId": id, "parent": parent, "branch": branch, "isolated": worktree.is_some(), "note": note, "time": now_iso() });
        self.log(EventKind::TempStart, Some(&id), info.clone());
        Ok(info)
    }

    /// Stop the process and tear down the worktree. Returns a sentence for the report.
    pub(crate) fn finish_temp_process(&mut self, id: &str) -> String {
        let session = self.rts.get(id).and_then(|r| r.session.clone());
        self.stop_session(id);
        if let Some(s) = session {
            for _ in 0..30 {
                if s.is_exited() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        let wt_file = self.layout.agent(id).dir().join("worktree.json");
        let Some(v) = std::fs::read_to_string(&wt_file)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        else {
            let cwd = self
                .registry
                .get(id)
                .map(|r| r.cwd.display().to_string())
                .unwrap_or_default();
            return format!("Temp `{id}` finished and was torn down. It ran in {cwd} (no worktree), so nothing to merge.");
        };
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_owned();
        let wt = git::Worktree {
            path: PathBuf::from(s("path")),
            branch: s("branch"),
            repo: PathBuf::from(s("repo")),
            base_commit: s("baseCommit"),
        };
        match git::finish_worktree(&wt) {
            Ok(f) => match f.kept_branch {
                Some(b) => format!(
                    "Temp `{id}` finished and was torn down. Its work is on branch `{b}` ({} commit(s){}). Nothing was pushed; merge it yourself.",
                    f.commits,
                    if f.committed_leftovers { ", leftovers committed by the app" } else { "" }
                ),
                None => format!("Temp `{id}` finished and was torn down. It made no commits; its branch was removed."),
            },
            Err(e) => format!("Temp `{id}` finished but its worktree could not be cleaned up: {e}"),
        }
    }

    /// A temp that cannot start because its model's usage limit is reached: stop it, drop it with
    /// its worktree, tell the lead (once per refused request) and return the
    /// reason for the failed request.
    pub(crate) fn refuse_temp_by_limit(
        &mut self,
        rec: &am_core::registry::AgentRecord,
        parent: &str,
        why: &str,
    ) -> String {
        let id = rec.id.clone();
        let _ = self.finish_temp_process(&id);
        self.remove_temp(&id, "usage limit reached");
        self.log(
            EventKind::Limit,
            Some(&id),
            json!({ "level": "start-blocked", "reason": why, "temp": true }),
        );
        self.fault("limit.start", Some(&id), format!("{}: {why}", rec.name));
        // One note per refused request: the lead waits for a `done` that never comes, so no
        // provider/model throttle here (each request is made by the lead, so it cannot flood).
        let _ = self.note_limit_status(
            &format!("temp:{id}"),
            "Temp not started: usage limit reached",
            &format!(
                "A temp requested by `{parent}` was not started and was torn down (no slot held): {why}. Ask again after the reset, or turn on \"Ignore limit\" for that model."
            ),
            std::time::Instant::now(),
        );
        self.limits.last_limit_note.remove(&format!("temp:{id}"));
        why.to_owned()
    }

    /// Drop the registry entry and the agent folder of a finished temp.
    pub(crate) fn remove_temp(&mut self, id: &str, why: &str) {
        {
            let res = self.registry.remove(&self.layout, id);
            self.note_err(
                "floor.file_write",
                None,
                "remove a temp from the registry",
                res,
            )
        };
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
        self.index_drop_agent(id);
        self.terminals.lock().unwrap().remove(id);
        let dir = self.layout.agent(id).dir().to_path_buf();
        for _ in 0..5 {
            if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.log(EventKind::TempDone, Some(id), json!({ "why": why }));
        self.notes_temp_ended(id, why);
    }

    pub(crate) fn stop_temp(&mut self, id: &str) {
        let Some(rec) = self.registry.get(id).cloned() else {
            return;
        };
        if !rec.is_temp {
            self.fault("spawner.not_temp", Some(id), format!("{id} is not a temp"));
            return;
        }
        let note = self.finish_temp_process(id);
        let parent = rec
            .parent
            .clone()
            .filter(|p| self.registry.get(p).is_some())
            .unwrap_or_else(|| LEAD_ID.to_owned());
        self.send_app_message(
            &parent,
            &format!("Temp {id} was stopped by the user"),
            &note,
        );
        self.remove_temp(id, "stopped");
    }

    pub(crate) fn start_held(&mut self, key: &str) {
        let path = PathBuf::from(key);
        let Some(src) = self
            .request_sources()
            .into_iter()
            .find(|s| path.parent() == Some(s.dir.as_path()))
        else {
            self.fault("spawner.held_missing", None, "held request not found");
            return;
        };
        let req = match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| SpawnRequest::parse(&t).map_err(|e| e.to_string()))
        {
            Ok(r) => r,
            Err(e) => {
                self.fail_request(&src, &path, &e);
                return;
            }
        };
        self.run_request(&src, &path, req);
        self.held.retain(|h| h.key != key);
    }

    pub(crate) fn discard_held(&mut self, key: &str) {
        let path = PathBuf::from(key);
        if let Some(src) = self
            .request_sources()
            .into_iter()
            .find(|s| path.parent() == Some(s.dir.as_path()))
        {
            self.fail_request(&src, &path, "discarded by the user");
        }
        self.held.retain(|h| h.key != key);
    }
}

fn file_age(p: &Path) -> Duration {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .unwrap_or(Duration::from_secs(3600))
}

fn file_time_iso(p: &Path) -> String {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .map(|t| {
            chrono::DateTime::<chrono::Utc>::from(t)
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        })
        .unwrap_or_default()
}
