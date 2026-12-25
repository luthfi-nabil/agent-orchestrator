//! M28 section 2. Durable admission precedes any selection, queue mutation or outbound page.
use super::{
    api::*,
    auth::Verdict,
    commands::{self, Command},
    engine::{self, Project},
    service::{row, Service},
    storage::*,
    transport::*,
};
use std::time::Instant;

const GONE: &str = "Project unavailable. Use /projects.";
const CLOSED: &str = "Selected project closed. Choose again with /projects and /use.";
const ITEM: &str = "Item unavailable.";
const INVALID: &str = "Invalid prompt.";
fn rows(list: &[Project], filter: Option<&str>) -> String {
    list.iter()
        .enumerate()
        .filter(|(_, t)| filter.is_none_or(|s| s.to_lowercase() == t.label.to_lowercase()))
        .map(|(i, t)| format!("{}. {} · {} active", i + 1, t.label, t.active))
        .collect::<Vec<_>>()
        .join("\n")
}
impl Service {
    pub fn handle(&mut self, p: Platform, e: &Inbound) -> Result<()> {
        let (verb, source) = match &e.payload {
            Payload::Command(s) => (commands::verb(s), s.as_str()),
            Payload::Contact { .. } => (BotVerb::Contact, ""),
            _ => (BotVerb::Unknown, ""),
        };
        let mut log = row(p, &e.sender, verb, BotOutcome::Rejected, "denied");
        if source.len() > 16384 || e.username.as_ref().is_some_and(|s| s.len() > 128) {
            log.reason = "oversized".into();
            return self.audit(log);
        }
        if self.state.card(p).installation != e.installation || !self.state.card(p).enabled {
            log.reason = "installation mismatch".into();
            return self.audit(log);
        }
        let before = self.pending.candidates.clone();
        let rev_before = self.state.revision;
        let seen_len_before = self.state.card(p).seen.len();
        let state_before = self.state.clone();
        let decision = self
            .pending
            .admit(p, self.state.card(p), &self.store, e, now());
        if self.pending.candidates != before {
            self.state.revision += 1
        }
        let silent_denial = matches!(decision, Verdict::Deny(_, None));
        let need_pre_save = !silent_denial
            || self.state.revision != rev_before
            || self.state.card(p).seen.len() != seen_len_before;
        if need_pre_save && self.state != state_before {
            self.store.save(&self.state)?;
        }
        let after_admit = self.state.clone();
        let mut contact = false;
        let result = match decision {
            Verdict::Deny(code, message) => {
                log.reason = code.into();
                message
            }
            Verdict::Challenge => {
                contact = true;
                log.reason = "verification".into();
                Some("Share my own contact".into())
            }
            Verdict::Allow(rule) => {
                if matches!(e.payload, Payload::Attachment) {
                    log.reason = "attachment".into();
                    Some("Text only. Use /help.".into())
                } else if self.backlog.entry(p).or_default().len() >= 128 {
                    log.reason = "busy".into();
                    Some("Busy. Try again.".into())
                } else {
                    let answer = match commands::parse(source, rule.operator) {
                        Ok(q) => self.execute(&rule, e, q, &mut log)?,
                        Err(text) => {
                            log.reason = "command refused".into();
                            text
                        }
                    };
                    Some(answer)
                }
            }
        };
        self.audit(log)?;
        if self.state != after_admit {
            self.store.save(&self.state)?;
        }
        if let Some(message) = result {
            self.send(p, &e.dm, Some(&e.event), message, contact)?
        }
        Ok(())
    }
    pub fn send(
        &mut self,
        p: Platform,
        dm: &str,
        event: Option<&str>,
        message: String,
        contact: bool,
    ) -> Result<()> {
        if !self.current() {
            return Ok(());
        }
        let message = if self.store.guard(&self.state, &message) {
            message
        } else {
            commands::HIDDEN.into()
        };
        let pages = commands::pages(&message);
        let buffer = self.backlog.entry(p).or_default();
        if buffer.len() + pages.len() > 512 {
            return self.audit(row(
                p,
                "",
                BotVerb::Unknown,
                BotOutcome::Failed,
                "outbound saturated",
            ));
        }
        let stamp = Instant::now();
        for (index, text) in pages.into_iter().enumerate() {
            buffer.push_back(Page {
                dm: dm.into(),
                event: event.map(str::to_owned),
                text,
                contact,
                index,
                epoch: self.epoch,
                stamp,
            })
        }
        Ok(())
    }
    fn execute(
        &mut self,
        r: &Rule,
        e: &Inbound,
        q: Command<'_>,
        log: &mut BotAudit,
    ) -> Result<String> {
        use BotVerb::*;
        let p = log.platform;
        if q.verb != Help {
            self.refresh_projects()?;
        }
        let c = self.state.card(p);
        let Some(u) = c.users.get_mut(&e.sender) else {
            return Ok(GONE.into());
        };
        let list: Vec<_> = self
            .tabs
            .iter()
            .filter(|t| r.allowed(&t.key))
            .cloned()
            .collect();
        let keys: Vec<_> = list.iter().map(|t| t.key.clone()).collect();
        log.reason = "unavailable".into();
        let answer = match q.verb {
            Help => commands::help(r.operator),
            Projects => {
                u.listing = keys;
                let mut text = if list.is_empty() {
                    "No open projects.".into()
                } else {
                    format!("Open projects\n{}", rows(&list, None))
                };
                if u.closed {
                    u.closed = false;
                    text = format!("{CLOSED}\n{text}")
                }
                text
            }
            Use => {
                let matches: Vec<_> = list
                    .iter()
                    .filter(|a| a.label.to_lowercase() == q.arg.to_lowercase())
                    .collect();
                let chosen = if let Ok(n) = q.arg.parse::<usize>() {
                    if keys != u.listing {
                        return Ok(GONE.into());
                    }
                    list.get(n.wrapping_sub(1))
                } else if matches.len() > 1 {
                    u.listing = keys;
                    return Ok(format!(
                        "Several projects match.\n{}",
                        rows(&list, Some(q.arg))
                    ));
                } else {
                    matches.first().copied()
                };
                let Some(t) = chosen else {
                    return Ok(GONE.into());
                };
                u.selected = Some(t.key.clone());
                u.closed = false;
                log.project_id = Some(t.key.clone());
                format!("Selected {}.", t.label)
            }
            _ => {
                if u.closed {
                    u.closed = false;
                    return Ok(CLOSED.into());
                }
                let Some(k) = &u.selected else {
                    return Ok("Choose a project with /projects and /use.".into());
                };
                let Some(t) = list.iter().find(|t| &t.key == k) else {
                    return Ok(GONE.into());
                };
                log.project_id = Some(t.key.clone());
                return self.scoped(t, r, e, q, log);
            }
        };
        log.outcome = BotOutcome::Accepted;
        log.reason = "local".into();
        Ok(answer)
    }
    fn scoped(
        &mut self,
        t: &Project,
        r: &Rule,
        e: &Inbound,
        q: Command<'_>,
        log: &mut BotAudit,
    ) -> Result<String> {
        let p = log.platform;
        if q.verb.submits_prompt() {
            return self.submit(t, r, e, q, log);
        }
        let c = self.state.card(p);
        let owns = |x: &Route| {
            x.user == e.sender
                && x.epoch == r.epoch
                && x.project == t.key
                && x.dm == e.dm
                && x.expires > now()
                && x.phase == Phase::Queued
        };
        if q.verb == BotVerb::Cancel {
            let Some(route) = c.routes.get(q.arg).filter(|x| owns(x)).cloned() else {
                return Ok(ITEM.into());
            };
            let tab = t.clone();
            let item = q.arg.to_owned();
            let cancelled = self.lane.call(self.epoch, move |floors| {
                engine::lookup(floors, &tab)
                    .is_some_and(|f| engine::cancel(f, &route, &item).is_ok())
            })?;
            if !cancelled {
                return Ok(ITEM.into());
            }
            let route = c.routes.get_mut(q.arg).unwrap();
            route.phase = Phase::Closed;
            log.item_id = Some(q.arg.into());
            log.agent_id = Some(route.agent.clone());
            log.outcome = BotOutcome::Cancelled;
            log.reason = "cancelled".into();
            return Ok(format!(
                "Cancelled {} for {} in {}.",
                q.arg, route.display, t.label
            ));
        }
        let owners = c.routes.iter().map(|(k, v)| (k.clone(), owns(v))).collect();
        let arg = q.arg.to_owned();
        let verb = q.verb;
        let tab = t.clone();
        let answer = self.lane.call(self.epoch, move |floors| {
            engine::lookup(floors, &tab)
                .map(|f| engine::snapshot(f, verb, &arg, &tab.label, &owners))
        })?;
        let Some(text) = answer else {
            return Ok(GONE.into());
        };
        if !text.starts_with("Agent unavailable") && !text.starts_with("No eligible") {
            log.outcome = BotOutcome::Accepted;
            log.reason = "local".into();
        }
        Ok(text)
    }
    fn submit(
        &mut self,
        t: &Project,
        r: &Rule,
        e: &Inbound,
        q: Command<'_>,
        log: &mut BotAudit,
    ) -> Result<String> {
        let p = log.platform;
        if !self.store.guard(&self.state, q.body) {
            return Ok(INVALID.into());
        }
        let (user, dm, epoch, key, body) = (
            e.sender.clone(),
            e.dm.clone(),
            r.epoch.clone(),
            t.key.clone(),
            q.body.to_owned(),
        );
        let target = if q.verb == BotVerb::Send {
            q.arg
        } else {
            "lead"
        }
        .to_owned();
        let tab = t.clone();
        let prepared = self.lane.call(self.epoch, move |floors| {
            let f = engine::lookup(floors, &tab).ok_or(GONE.to_owned())?;
            engine::prepare(f, p, (&user, &dm), &epoch, &key, &target, &body)
        })?;
        let (route, item) = match prepared {
            Ok(data) => data,
            Err(msg) => return Ok(msg),
        };
        let handle = item.id.clone();
        log.item_id = Some(handle.clone());
        log.agent_id = Some(route.agent.clone());
        self.state
            .card(p)
            .routes
            .insert(handle.clone(), route.clone());
        log.reason = "reserved".into();
        self.audit(BotAudit {
            outcome: BotOutcome::Unknown,
            ..log.clone()
        })?;
        self.store.save(&self.state)?;
        let tab = t.clone();
        let name = route.display.clone();
        let accepted = self.lane.call(self.epoch, move |floors| {
            let f = engine::lookup(floors, &tab).ok_or("Agent unavailable.")?;
            engine::enqueue(f, &route, item, p)
        });
        let saved = self.state.card(p).routes.get_mut(&handle).unwrap();
        match accepted {
            Ok(Ok(state)) => {
                saved.phase = Phase::Queued;
                log.outcome = BotOutcome::Accepted;
                log.reason = "queued".into();
                Ok(format!("{} · {name} · {handle} · {state}.", t.label))
            }
            Ok(Err(msg)) => {
                saved.phase = Phase::Closed;
                log.reason = "queue error".into();
                Ok(msg.into())
            }
            Err(_) => {
                log.outcome = BotOutcome::Unknown;
                Ok("Outcome uncertain. Check /queue.".into())
            }
        }
    }
}
