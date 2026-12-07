//! Connection requests (milestone 8, plan-m8.md section 1.3 and 1.5): the orchestrator asks for
//! a mission or webhook change by writing one JSON file into
//! `agents/lead/connections/requests/`. The app applies it (or asks the user), writes
//! `connections/results/<id>.json` and removes the request. A request in any other agent's
//! folder is refused.

use crate::approval::{
    describe_mission, describe_mission_edit, describe_webhook, describe_webhook_edit, EntryKind,
};
use crate::floor::Floor;
use am_core::appstate::ApprovalSetting;
use am_core::automation::{Approval, MissionDraft, WebhookDraft};
use am_core::connreq::{parse_request, ConnOp, ConnRequest, ConnResult, ResultStatus};
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use am_core::message;
use chrono::Local;
use serde_json::json;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// Result files are removed after this long.
pub const RESULT_KEEP: Duration = Duration::from_secs(24 * 3600);

fn file_age(p: &Path) -> Duration {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .unwrap_or(Duration::from_secs(3600))
}

fn stem_id(p: &Path) -> String {
    let s: String = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if am_core::connreq::valid_request_id(&c.to_string()) {
                c
            } else {
                '_'
            }
        })
        .take(am_core::connreq::MAX_ID_LEN)
        .collect();
    if s.is_empty() {
        "unknown".into()
    } else {
        s
    }
}

impl Floor {
    pub(crate) fn write_conn_result(&self, agent: &str, r: &ConnResult) {
        let dir = self.layout.agent(agent).connections_results();
        {
            let res = std::fs::create_dir_all(&dir);
            self.note_err(
                "floor.file_write",
                None,
                "create the connections folder",
                res,
            )
        };
        if let Ok(text) = serde_json::to_string_pretty(r) {
            {
                let res = am_core::fsutil::atomic_write(
                    &dir.join(format!("{}.json", r.id)),
                    text.as_bytes(),
                );
                self.note_err("floor.file_write", None, "write the connection result", res)
            };
        }
    }

    fn log_conn(&self, agent: &str, action: &str, r: &ConnResult) {
        self.log(
            EventKind::Connection,
            Some(agent),
            json!({ "action": action, "request": r.id, "op": r.op, "reason": r.reason }),
        );
    }

    /// Scan every agent's request folder: the orchestrator's requests are applied, anyone
    /// else's are refused. Also removes old result files.
    pub(crate) fn scan_connections(&mut self) {
        let ids: Vec<String> = self.registry.agents.iter().map(|a| a.id.clone()).collect();
        let mut settings_read = false;
        for agent in ids {
            let dir = self.layout.agent(&agent).connections_requests();
            for path in message::json_files(&dir).into_iter().take(50) {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let parsed = parse_request(&text);
                // A half-written file is not valid JSON yet: look again on the next scan.
                if let Err(r) = &parsed {
                    if r.reason.starts_with("not valid JSON")
                        && file_age(&path) < Duration::from_millis(1500)
                    {
                        continue;
                    }
                }
                if !settings_read {
                    self.automations.refresh_settings();
                    settings_read = true;
                }
                let result = if agent != LEAD_ID {
                    let (id, op) = match &parsed {
                        Ok(r) => (r.id.clone(), r.op.name().to_owned()),
                        Err(r) => (
                            r.id.clone().unwrap_or_else(|| stem_id(&path)),
                            r.op.clone().unwrap_or_else(|| "unknown".into()),
                        ),
                    };
                    let r = ConnResult::refused(
                        &id,
                        &op,
                        "only the orchestrator may change automations",
                    );
                    self.log_conn(&agent, "denied", &r);
                    r
                } else {
                    match parsed {
                        Ok(req) => {
                            let r = self.run_conn_request(&req, &text);
                            let action = if r.status == ResultStatus::Refused {
                                "refused"
                            } else {
                                "applied"
                            };
                            self.log_conn(&agent, action, &r);
                            r
                        }
                        Err(refusal) => {
                            let mut r = ConnResult::from_refusal(&refusal);
                            if refusal.id.is_none() {
                                r.id = stem_id(&path);
                            }
                            self.log_conn(&agent, "refused", &r);
                            r
                        }
                    }
                };
                self.write_conn_result(&agent, &result);
                // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
                let _ = std::fs::remove_file(&path);
                {
                    let res = self.automations.persist();
                    self.note_err(
                        "automations.save",
                        None,
                        "save missions after a connection request",
                        res,
                    )
                };
            }
            // Old results go after 24 hours.
            let results = self.layout.agent(&agent).connections_results();
            for p in message::json_files(&results) {
                if file_age(&p) > RESULT_KEEP {
                    // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }

    fn run_conn_request(&mut self, req: &ConnRequest, raw: &str) -> ConnResult {
        let op = req.op.name();
        let refuse = |why: String| ConnResult::refused(&req.id, op, why);
        let now = chrono::Utc::now();
        let local = now.with_timezone(&Local);
        let ask = self.automations.approval == ApprovalSetting::Ask;
        match &req.op {
            ConnOp::List => ConnResult::new(&req.id, op, ResultStatus::Applied),
            ConnOp::MissionAdd(d) => self.conn_mission_add(req, d, raw, ask),
            ConnOp::WebhookAdd(d) => self.conn_webhook_add(req, d, raw, ask),
            ConnOp::MissionRemove { mission_id } => {
                let Some(m) = self.automations.store.mission(mission_id).cloned() else {
                    return refuse(format!("no mission {mission_id}"));
                };
                self.cancel_approvals_for(mission_id, "The mission was removed");
                self.automations.remove(mission_id);
                self.log(
                    EventKind::Mission,
                    None,
                    json!({ "action": "remove", "mission": mission_id, "label": m.label, "by": "lead" }),
                );
                let mut r = ConnResult::new(&req.id, op, ResultStatus::Applied);
                r.mission_id = Some(mission_id.clone());
                r
            }
            ConnOp::WebhookRemove { webhook_id } => {
                let Some(w) = self.automations.store.webhook(webhook_id).cloned() else {
                    return refuse(format!("no webhook {webhook_id}"));
                };
                self.cancel_approvals_for(webhook_id, "The webhook was removed");
                self.automations.store.remove_webhook(webhook_id);
                self.automations.mark_dirty();
                {
                    let res = self.secrets().delete_webhook_secret(webhook_id);
                    self.note_err("secrets.store", None, "delete a webhook secret", res)
                };
                self.log(
                    EventKind::Webhook,
                    None,
                    json!({ "action": "remove", "webhook": webhook_id, "name": w.name, "by": "lead" }),
                );
                let mut r = ConnResult::new(&req.id, op, ResultStatus::Applied);
                r.webhook_id = Some(webhook_id.clone());
                r
            }
            ConnOp::MissionEdit { mission_id, patch } => {
                let Some(cur) = self.automations.store.mission(mission_id).cloned() else {
                    return refuse(format!("no mission {mission_id}"));
                };
                if cur.approval != Approval::Approved {
                    return refuse(format!(
                        "mission \"{}\" is {}: it cannot be edited yet",
                        cur.label,
                        if cur.approval == Approval::Waiting {
                            "waiting for the user's answer"
                        } else {
                            "refused"
                        }
                    ));
                }
                if ask
                    && patch.needs_approval(&cur)
                    && !self.automations.approvals.for_target(mission_id).is_empty()
                {
                    return refuse(
                        "an earlier change of this mission still waits for the user".into(),
                    );
                }
                if let Err(e) = cur.clone().apply(patch, local) {
                    return refuse(e.to_string());
                }
                let mut r = ConnResult::new(&req.id, op, ResultStatus::Applied);
                r.mission_id = Some(mission_id.clone());
                if ask && patch.needs_approval(&cur) {
                    let q = format!(
                        "**The orchestrator wants to change the mission \"{}\".**\n\n{}",
                        cur.label,
                        describe_mission_edit(&cur, patch)
                    );
                    match self.ask_approval(
                        EntryKind::MissionEdit,
                        &req.id,
                        mission_id,
                        raw,
                        format!("Allow change of mission \"{}\"?", cur.label),
                        q,
                        ["Allow", "Refuse"],
                        None,
                    ) {
                        Ok(_) => r.status = ResultStatus::WaitingApproval,
                        Err(e) => return refuse(e),
                    }
                } else {
                    let m = self.automations.store.mission_mut(mission_id).unwrap();
                    {
                        let res = m.apply(patch, local);
                        self.note_err("automations.save", None, "apply a mission change", res)
                    };
                    self.automations.mark_dirty();
                    self.log(
                        EventKind::Mission,
                        None,
                        json!({ "action": "edit", "mission": mission_id, "by": "lead" }),
                    );
                }
                r
            }
            ConnOp::WebhookEdit { webhook_id, patch } => {
                let Some(cur) = self.automations.store.webhook(webhook_id).cloned() else {
                    return refuse(format!("no webhook {webhook_id}"));
                };
                if cur.approval != Approval::Approved {
                    return refuse(format!(
                        "webhook \"{}\" is {}: it cannot be edited yet",
                        cur.name,
                        if cur.approval == Approval::Waiting {
                            "waiting for the user's answer"
                        } else {
                            "refused"
                        }
                    ));
                }
                if ask
                    && patch.needs_approval(&cur)
                    && !self.automations.approvals.for_target(webhook_id).is_empty()
                {
                    return refuse(
                        "an earlier change of this webhook still waits for the user".into(),
                    );
                }
                if let Err(e) = cur.clone().apply(patch) {
                    return refuse(e.to_string());
                }
                let port = self.automations.port();
                let mut r = ConnResult::new(&req.id, op, ResultStatus::Applied);
                r.webhook_id = Some(webhook_id.clone());
                r.url = Some(cur.url(port));
                if ask && patch.needs_approval(&cur) {
                    let q = format!(
                        "**The orchestrator wants to change the webhook \"{}\".**\n\n{}",
                        cur.name,
                        describe_webhook_edit(&cur, patch)
                    );
                    match self.ask_approval(
                        EntryKind::WebhookEdit,
                        &req.id,
                        webhook_id,
                        raw,
                        format!("Allow change of webhook \"{}\"?", cur.name),
                        q,
                        ["Allow", "Refuse"],
                        None,
                    ) {
                        Ok(_) => r.status = ResultStatus::WaitingApproval,
                        Err(e) => return refuse(e),
                    }
                } else {
                    let w = self.automations.store.webhook_mut(webhook_id).unwrap();
                    {
                        let res = w.apply(patch);
                        self.note_err("automations.save", None, "apply a webhook change", res)
                    };
                    self.automations.mark_dirty();
                    self.log(
                        EventKind::Webhook,
                        None,
                        json!({ "action": "edit", "webhook": webhook_id, "by": "lead" }),
                    );
                }
                r
            }
        }
    }

    fn conn_mission_add(
        &mut self,
        req: &ConnRequest,
        d: &MissionDraft,
        raw: &str,
        ask: bool,
    ) -> ConnResult {
        let op = req.op.name();
        let local = chrono::Utc::now().with_timezone(&Local);
        let approval = if ask {
            Approval::Waiting
        } else {
            Approval::Approved
        };
        let id = match self
            .automations
            .store
            .add_mission(d, approval, "lead", local)
        {
            Ok(id) => id,
            Err(e) => return ConnResult::refused(&req.id, op, e.to_string()),
        };
        self.automations.mark_dirty();
        let mut r = ConnResult::new(&req.id, op, ResultStatus::Applied);
        r.mission_id = Some(id.clone());
        if ask {
            let m = self.automations.store.mission(&id).cloned().unwrap();
            let q = format!(
                "**The orchestrator wants to add a mission.**\n\n{}",
                describe_mission(&m)
            );
            match self.ask_approval(
                EntryKind::MissionAdd,
                &req.id,
                &id,
                raw,
                format!("Allow new mission \"{}\"?", m.label),
                q,
                ["Allow", "Refuse"],
                None,
            ) {
                Ok(_) => r.status = ResultStatus::WaitingApproval,
                Err(e) => {
                    self.automations.store.remove_mission(&id);
                    return ConnResult::refused(&req.id, op, e);
                }
            }
        }
        self.log(
            EventKind::Mission,
            None,
            json!({ "action": "add", "mission": id, "label": d.label, "by": "lead", "waiting": ask }),
        );
        r
    }

    fn conn_webhook_add(
        &mut self,
        req: &ConnRequest,
        d: &WebhookDraft,
        raw: &str,
        ask: bool,
    ) -> ConnResult {
        let op = req.op.name();
        let local = chrono::Utc::now().with_timezone(&Local);
        let approval = if ask {
            Approval::Waiting
        } else {
            Approval::Approved
        };
        let id = match self
            .automations
            .store
            .add_webhook(d, approval, "lead", local)
        {
            Ok(id) => id,
            Err(e) => return ConnResult::refused(&req.id, op, e.to_string()),
        };
        if let Err(e) = self.make_webhook_secret(&id) {
            self.automations.store.remove_webhook(&id);
            return ConnResult::refused(
                &req.id,
                op,
                format!("cannot save the webhook secret: {e}"),
            );
        }
        self.automations.mark_dirty();
        let port = self.automations.port();
        let w = self.automations.store.webhook(&id).cloned().unwrap();
        let mut r = ConnResult::new(&req.id, op, ResultStatus::Applied);
        r.webhook_id = Some(id.clone());
        r.url = Some(w.url(port));
        if ask {
            let q = format!(
                "**The orchestrator wants to add a webhook.**\n\n{}",
                describe_webhook(&w, &w.url(port))
            );
            match self.ask_approval(
                EntryKind::WebhookAdd,
                &req.id,
                &id,
                raw,
                format!("Allow new webhook \"{}\"?", w.name),
                q,
                ["Allow", "Refuse"],
                None,
            ) {
                Ok(_) => r.status = ResultStatus::WaitingApproval,
                Err(e) => {
                    self.automations.store.remove_webhook(&id);
                    {
                        let res = self.secrets().delete_webhook_secret(&id);
                        self.note_err("secrets.store", None, "delete a webhook secret", res)
                    };
                    return ConnResult::refused(&req.id, op, e);
                }
            }
        }
        self.log(
            EventKind::Webhook,
            None,
            json!({ "action": "add", "webhook": id, "name": d.name, "by": "lead", "waiting": ask }),
        );
        r
    }
}
