//! M28 section 2.1. Only typed proof and explicit terminal events move a route forward.
use super::{
    api::*,
    engine::{self, Project},
    service::{row, Service},
    storage::*,
};
use crate::floor::Floor;
use std::collections::HashMap;
impl Floor {
    /// Called after a successful direct desktop post. Never accept a destination from a post.
    pub(crate) fn bot_reply(
        &mut self,
        sender: &str,
        reply: Option<&str>,
        body: &str,
        copied_names: &[String],
    ) {
        let Some(key) = reply.filter(|v| v.len() == 32 && v.bytes().all(|x| x.is_ascii_hexdigit()))
        else {
            return;
        };
        if self.bot_identity.is_none() || self.bot_answers.len() >= 128 {
            return;
        }
        if let Some(a) = self.registry.get(sender) {
            self.bot_answers.push(Answer {
                agent: sender.into(),
                instance: engine::instance(a),
                reply: key.into(),
                body: body.chars().take(32000).collect(),
                names: copied_names
                    .iter()
                    .map(|n| super::commands::copied_name(n))
                    .collect(),
            });
        }
    }
}
pub(crate) struct Answer {
    agent: String,
    instance: String,
    reply: String,
    body: String,
    names: Vec<String>,
}
impl Service {
    pub fn outcomes(&mut self) -> Result<()> {
        let mut watch = vec![];
        for p in Platform::ALL {
            let c = self.state.card(p);
            c.routes
                .retain(|_, v| v.expires > now() && v.phase != Phase::Closed);
            for (key, r) in &c.routes {
                if let Some(t) = self.tabs.iter().find(|t| t.key == r.project) {
                    watch.push((p, t.clone(), key.clone(), r.clone()))
                }
            }
        }
        let (notices, answers) = self.lane.call(self.epoch, move |floors| {
            let mut events = vec![];
            let mut replies = vec![];
            for (_, f) in floors.iter_mut() {
                let Some(identity) = f.bot_identity.clone() else {
                    continue;
                };
                for (agent, runtime) in &mut f.rts {
                    events.extend(
                        runtime
                            .bot_outcomes
                            .drain(..)
                            .map(|(key, result)| (identity.clone(), agent.clone(), key, result)),
                    );
                }
                replies.extend(f.bot_answers.drain(..).map(|ans| (identity.clone(), ans)));
            }
            for (_, t, k, r) in &watch {
                if r.phase == Phase::Delivered {
                    continue;
                }
                if let Some(f) = engine::lookup(floors, t) {
                    if let Some(result) = engine::recover(f, r, k) {
                        events.push((t.identity.clone(), r.agent.clone(), k.clone(), result));
                    }
                }
            }
            (events, replies)
        })?;
        self.notices.extend(notices);
        for (identity, ans) in answers {
            for p in Platform::ALL {
                if let Some((key, _)) = self.state.card(p).routes.iter().find(|(_, r)| {
                    r.reply == ans.reply
                        && r.agent == ans.agent
                        && r.instance == ans.instance
                        && self
                            .tabs
                            .iter()
                            .any(|t| t.identity == identity && t.key == r.project)
                }) {
                    self.answers.entry(key.clone()).or_insert(ans);
                    break;
                }
            }
        }
        while let Some((identity, agent, key, result)) = self.notices.pop_front() {
            for p in Platform::ALL {
                if let Some(r) = self.state.card(p).routes.get(&key).cloned() {
                    if r.agent == agent
                        && r.phase != Phase::Closed
                        && self
                            .tabs
                            .iter()
                            .any(|t| t.identity == identity && t.key == r.project)
                    {
                        self.terminal(p, &key, r, result)?;
                    }
                }
            }
        }
        self.answers_ready()
    }
    fn authorized(&mut self, p: Platform, r: &Route) -> Option<Project> {
        let c = self.state.card(p);
        if r.expires <= now()
            || !c.enabled
            || !c.grants.iter().any(|g| {
                g.epoch == r.epoch
                    && g.bound.as_ref() == Some(&r.user)
                    && g.operator
                    && g.allowed(&r.project)
            })
        {
            return None;
        }
        self.tabs.iter().find(|t| t.key == r.project).cloned()
    }
    fn terminal(&mut self, p: Platform, key: &str, r: Route, outcome: BotOutcome) -> Result<()> {
        use BotOutcome::*;
        if r.phase == Phase::Delivered || r.phase == Phase::Closed {
            return Ok(());
        }
        let route = self.state.card(p).routes.get_mut(key).unwrap();
        route.phase = if outcome == Delivered {
            route.expires = now() + 86400;
            Phase::Delivered
        } else {
            Phase::Closed
        };
        let Some(t) = self.authorized(p, &r) else {
            return Ok(());
        };
        let reason = match outcome {
            Delivered => "delivered",
            Cancelled => "failed: cancelled",
            _ => "failed: delivery unconfirmed",
        };
        let mut log = row(p, &r.user, BotVerb::Send, outcome, reason);
        log.project_id = Some(t.key);
        log.agent_id = Some(r.agent);
        log.item_id = Some(key.into());
        self.audit(log)?;
        self.store.save(&self.state)?;
        self.send(
            p,
            &r.dm,
            None,
            format!("{} · {} · {key} · {reason}.", t.label, r.display),
            false,
        )
    }
    fn answers_ready(&mut self) -> Result<()> {
        let mut waiting = HashMap::new();
        for (key, a) in std::mem::take(&mut self.answers) {
            for p in Platform::ALL {
                let Some(r) = self.state.card(p).routes.get(&key).cloned() else {
                    continue;
                };
                if r.phase == Phase::Queued || r.phase == Phase::Reserved {
                    waiting.insert(key, a);
                    break;
                }
                let Some(t) = self.authorized(p, &r) else {
                    break;
                };
                if r.phase != Phase::Delivered || r.reply != a.reply || a.instance != r.instance {
                    break;
                }
                let tab = t.clone();
                let route = r.clone();
                let item = key.clone();
                let safe = self.lane.call(self.epoch, move |fs| {
                    engine::lookup(fs, &tab).is_some_and(|f| {
                        engine::recover(f, &route, &item) == Some(BotOutcome::Delivered)
                    })
                })?;
                if !safe {
                    break;
                }
                self.state.card(p).routes.get_mut(&key).unwrap().phase = Phase::Closed;
                self.store.save(&self.state)?;
                self.audit(row(
                    p,
                    &r.user,
                    BotVerb::Answer,
                    BotOutcome::Replied,
                    "reply consumed",
                ))?;
                let mut body = super::commands::prose(&a.body);
                for name in a.names {
                    body.push_str("\nAttachments: ");
                    body.push_str(&name);
                }
                self.send(
                    p,
                    &r.dm,
                    None,
                    format!("{} · {} · {key}\n{body}", t.label, r.display),
                    false,
                )?;
                break;
            }
        }
        self.answers = waiting;
        Ok(())
    }
}
