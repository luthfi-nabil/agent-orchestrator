//! Demo backend for the Automations and Connections screens (`AM_DEMO=1`): a real
//! `AutomationStore` in memory, so the forms, limits and states behave as in the engine.
//! Nothing runs on a timer; Run now adds a run record. Secret names are kept, values never.

use am_core::automation::{
    fmt_time, Approval, AutomationStore, CallOutcome, CallRecord, MissionDraft, Pending,
    RunOutcome, RunRecord, Schedule, WebhookAuth, WebhookDraft,
};
use chrono::{Duration, Local, Utc};

use crate::automations::*;
use crate::bridge::{EngineCommand, EngineEvent};
use crate::model::FloorId;

pub struct DemoAuto {
    store: AutomationStore,
    ask_first: bool,
    secrets: Vec<SecretRow>,
    /// A fixed sample secret for Reveal.
    secret_value: &'static str,
}

fn at(hours_ago: i64) -> String {
    fmt_time(Utc::now() - Duration::hours(hours_ago))
}

impl DemoAuto {
    pub fn seed(folder: &str) -> Self {
        let now = Local::now();
        let mut store = AutomationStore::new(folder);
        let mk = |label: &str, to: &str, body: &str, schedule: Schedule| MissionDraft {
            label: label.into(),
            to: to.into(),
            body: body.into(),
            schedule,
            enabled: true,
        };
        let a = store
            .add_mission(
                &mk(
                    "Board update",
                    "lead",
                    "Move finished cards, name blockers, post one report in chat.",
                    Schedule::Interval { every_minutes: 720 },
                ),
                Approval::Approved,
                "lead",
                now,
            )
            .unwrap();
        let b = store
            .add_mission(
                &mk(
                    "Morning standup",
                    "lead",
                    "Ask every agent for one line: done, doing, blocked.",
                    Schedule::Weekly {
                        days: vec![1, 2, 3, 4, 5],
                        minute: 540,
                    },
                ),
                Approval::Approved,
                "user",
                now,
            )
            .unwrap();
        let c = store
            .add_mission(
                &mk(
                    "Dependency check",
                    "temp",
                    "Check the lock files for security advisories.",
                    Schedule::Interval {
                        every_minutes: 1440,
                    },
                ),
                Approval::Approved,
                "lead",
                now,
            )
            .unwrap();
        let _ = store.add_mission(
            &mk(
                "Inbox triage",
                "lead",
                "Read the chat and Ask me. Answer what you can.",
                Schedule::Interval { every_minutes: 30 },
            ),
            Approval::Waiting,
            "lead",
            now,
        );
        let run = |hrs: i64, o: RunOutcome, d: Option<&str>| RunRecord {
            at: at(hrs),
            outcome: o,
            detail: d.map(Into::into),
            item: None,
        };
        if let Some(m) = store.mission_mut(&a) {
            m.runs = vec![
                run(2, RunOutcome::Queued, None),
                run(14, RunOutcome::SkippedPreviousQueued, None),
                run(26, RunOutcome::Queued, None),
            ];
            m.last_run = m.runs.first().cloned();
        }
        if let Some(m) = store.mission_mut(&b) {
            m.pending = Some(Pending {
                due_at: at(3),
                missed: 1,
            });
            m.runs = vec![run(52, RunOutcome::Queued, None)];
        }
        if let Some(m) = store.mission_mut(&c) {
            m.pending = Some(Pending {
                due_at: at(30),
                missed: 2,
            });
            m.runs = vec![run(40, RunOutcome::Failed, Some("temps are off"))];
            m.last_run = m.runs.first().cloned();
        }
        let wd = |name: &str, desc: &str, to: &str, auth: WebhookAuth, hold: bool| WebhookDraft {
            name: name.into(),
            description: desc.into(),
            to: to.into(),
            prompt: "Handle this request and open a card if it is a bug.".into(),
            auth,
            hold,
            enabled: true,
        };
        let w1 = store
            .add_webhook(
                &wd(
                    "Support desk",
                    "New tickets from the help desk",
                    "lead",
                    WebhookAuth::Bearer,
                    false,
                ),
                Approval::Approved,
                "lead",
                now,
            )
            .unwrap();
        let _ = store.add_webhook(
            &wd(
                "CI failed",
                "The build server reports a red main",
                "lead",
                WebhookAuth::Hmac,
                false,
            ),
            Approval::Approved,
            "user",
            now,
        );
        let _ = store.add_webhook(
            &wd(
                "Contact form",
                "Messages from the public form",
                "temp",
                WebhookAuth::Header,
                true,
            ),
            Approval::Approved,
            "user",
            now,
        );
        let call = |hrs: i64, o: CallOutcome, card: Option<&str>, why: Option<&str>| CallRecord {
            at: at(hrs),
            outcome: o,
            detail: why.map(Into::into),
            card: card.map(Into::into),
        };
        if let Some(w) = store.webhook_mut(&w1) {
            w.calls = vec![
                call(1, CallOutcome::Accepted, Some("DEMO-41"), None),
                call(3, CallOutcome::Rejected, None, Some("auth")),
                call(20, CallOutcome::Held, Some("DEMO-38"), None),
            ];
            w.last_call = w.calls.first().cloned();
        }
        Self {
            store,
            ask_first: true,
            secrets: vec![
                SecretRow {
                    name: "GITHUB_TOKEN".into(),
                    warning: None,
                },
                SecretRow {
                    name: "OPENAI_API_KEY".into(),
                    warning: am_core::secretname::api_key_warning("OPENAI_API_KEY"),
                },
            ],
            secret_value: "c2FtcGxlLW9ubHktbm90LWEtcmVhbC1zZWNyZXQ",
        }
    }

    pub fn data(&self) -> AutoData {
        AutoData {
            loaded: true,
            missions: self.store.missions.clone(),
            webhooks: self.store.webhooks.clone(),
            waiting: vec![],
            ask_first: self.ask_first,
            pending_count: self.store.pending_count(),
            waiting_count: self.store.waiting_count(),
        }
    }

    pub fn automations_targeting(
        &self,
        agent_id: &str,
    ) -> Vec<crate::handoff::HandoffAutomationRef> {
        let mut out = Vec::new();
        for m in &self.store.missions {
            if m.to == agent_id {
                out.push(crate::handoff::HandoffAutomationRef {
                    id: m.id.clone(),
                    kind: "mission".to_string(),
                    label: m.label.clone(),
                    enabled: m.enabled,
                });
            }
        }
        for w in &self.store.webhooks {
            if w.to == agent_id {
                out.push(crate::handoff::HandoffAutomationRef {
                    id: w.id.clone(),
                    kind: "webhook".to_string(),
                    label: w.name.clone(),
                    enabled: w.enabled,
                });
            }
        }
        out
    }

    pub fn event(&self, floor: FloorId) -> EngineEvent {
        EngineEvent::Automations {
            floor,
            data: Box::new(self.data()),
            secrets: self.secrets.clone(),
        }
    }

    /// Returns the events to send, or `None` when the command is not one of ours.
    pub fn handle(&mut self, floor: FloorId, cmd: &EngineCommand) -> Option<Vec<EngineEvent>> {
        let now = Local::now();
        let mut out = vec![];
        match cmd {
            EngineCommand::ReadAutomations => {}
            EngineCommand::MissionSave(s) => {
                let d = MissionDraft {
                    label: s.label.clone(),
                    to: s.to.clone(),
                    body: s.body.clone(),
                    schedule: s.schedule.clone(),
                    enabled: s.enabled,
                };
                match &s.id {
                    None => {
                        if let Err(e) = self.store.add_mission(&d, Approval::Approved, "user", now)
                        {
                            out.push(EngineEvent::Error(e.to_string()));
                        }
                    }
                    Some(id) => {
                        if let Some(m) = self.store.mission_mut(id) {
                            m.label = d.label;
                            m.to = d.to;
                            m.body = d.body;
                            m.schedule = d.schedule;
                            m.enabled = d.enabled;
                        }
                    }
                }
            }
            EngineCommand::MissionRemove(id) => {
                self.store.remove_mission(id);
            }
            EngineCommand::MissionRunNow(id) | EngineCommand::MissionSkip(id) => {
                let run = matches!(cmd, EngineCommand::MissionRunNow(_));
                if let Some(m) = self.store.mission_mut(id) {
                    m.pending = None;
                    m.push_run(RunRecord {
                        at: fmt_time(Utc::now()),
                        outcome: if run {
                            RunOutcome::Queued
                        } else {
                            RunOutcome::SkippedByUser
                        },
                        detail: None,
                        item: None,
                    });
                }
            }
            EngineCommand::WebhookSave(s) => {
                let d = WebhookDraft {
                    name: s.name.clone(),
                    description: s.description.clone(),
                    to: s.to.clone(),
                    prompt: s.prompt.clone(),
                    auth: s.auth,
                    hold: s.hold,
                    enabled: s.enabled,
                };
                match &s.id {
                    None => {
                        if let Err(e) = self.store.add_webhook(&d, Approval::Approved, "user", now)
                        {
                            out.push(EngineEvent::Error(e.to_string()));
                        }
                    }
                    Some(id) => {
                        if let Some(w) = self.store.webhook_mut(id) {
                            w.name = d.name;
                            w.description = d.description;
                            w.to = d.to;
                            w.prompt = d.prompt;
                            w.auth = d.auth;
                            w.hold = d.hold;
                            w.enabled = d.enabled;
                        }
                    }
                }
            }
            EngineCommand::WebhookRemove(id) => {
                self.store.remove_webhook(id);
            }
            EngineCommand::WebhookRotate(_) => {}
            EngineCommand::WebhookReveal(id) => out.push(EngineEvent::WebhookSecret {
                floor,
                id: id.clone(),
                value: Secret(self.secret_value.into()),
            }),
            EngineCommand::SetAutomationApproval(s) => {
                self.ask_first = *s == am_core::appstate::ApprovalSetting::Ask;
            }
            EngineCommand::SecretSave { name, .. } => {
                self.secrets.retain(|s| &s.name != name);
                self.secrets.push(SecretRow {
                    name: name.clone(),
                    warning: am_core::secretname::api_key_warning(name),
                });
                self.secrets.sort_by(|a, b| a.name.cmp(&b.name));
            }
            EngineCommand::SecretDelete(name) => self.secrets.retain(|s| &s.name != name),
            _ => return None,
        }
        out.insert(0, self.event(floor));
        Some(out)
    }
}
