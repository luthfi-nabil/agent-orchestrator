//! M28 section 3. Binding evidence is ephemeral. Only the desktop can turn it into a grant.
use super::{api::*, storage::*, transport::*};
use std::collections::BTreeMap;

pub(super) const OP: &str = "Operator access required.";
const HOUR: i64 = 3600;
pub(super) enum Verdict {
    Allow(Rule),
    Deny(&'static str, Option<String>),
    Challenge,
}
#[derive(Default)]
pub(super) struct Pending {
    pub candidates: Vec<Candidate>,
    challenges: BTreeMap<(String, String), i64>,
}
pub(super) fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}
fn handle(s: &str) -> String {
    s.trim().trim_start_matches('@').to_ascii_lowercase()
}
fn phone(s: &str) -> Result<String> {
    let digits = s.trim().trim_start_matches('+');
    if !(7..=15).contains(&digits.len())
        || digits.starts_with('0')
        || !digits.bytes().all(|c| c.is_ascii_digit())
    {
        return Err("Invalid international number");
    }
    Ok(digits.into())
}
impl Rule {
    pub fn allowed(&self, project: &str) -> bool {
        self.all || self.projects.iter().any(|k| k == project)
    }
    pub fn view(&self, platform: Platform) -> Grant {
        let identity = match &self.identity {
            Identity::Id(s) => Principal::UserId(s.clone()),
            Identity::Handle(s) => Principal::Username(s.clone()),
            Identity::Phone(_) => Principal::Phone("••••".into()),
        };
        Grant {
            id: self.id.clone(),
            platform,
            identity,
            access: if self.operator {
                Access::Operator
            } else {
                Access::View
            },
            projects: self.projects.clone(),
            all: self.all,
            bound_id: self.bound.clone(),
        }
    }
}
pub(super) fn save_rule(s: &mut State, store: &Store, g: Grant, ack: bool) -> Result<()> {
    if g.projects
        .iter()
        .any(|k| !s.projects.values().any(|v| v == k))
    {
        return Err("Project unavailable");
    }
    let p = g.platform;
    let c = s.card(p);
    if c.slot.is_none() {
        return Err("Save credentials first");
    }
    let old = c.grants.iter().find(|r| r.id == g.id);
    if !g.id.is_empty() && old.is_none() {
        return Err("Unknown grant");
    }
    let operator = g.access == Access::Operator;
    if operator && !ack && !old.is_some_and(|r| r.operator) {
        return Err("Operator acknowledgement required");
    }
    let identity = match g.identity {
        Principal::UserId(v) if valid_id(&v) => Identity::Id(v),
        Principal::Username(v)
            if !handle(&v).is_empty()
                && v.len() <= 80
                && handle(&v)
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)) =>
        {
            Identity::Handle(handle(&v))
        }
        Principal::Phone(v) if p == Platform::Telegram => {
            if v == "••••" {
                match old.map(|r| &r.identity) {
                    Some(Identity::Phone(v)) => Identity::Phone(v.clone()),
                    _ => return Err("Enter number"),
                }
            } else {
                Identity::Phone(store.digest(&format!("phone:{}", phone(&v)?)))
            }
        }
        _ => return Err("Invalid identity"),
    };
    if operator && !ack && old.is_some_and(|r| r.identity != identity) {
        return Err("Operator acknowledgement required");
    }
    let bound = match &identity {
        Identity::Id(v) => Some(v.clone()),
        _ => old
            .filter(|r| r.identity == identity)
            .and_then(|r| r.bound.clone()),
    };
    if c.grants
        .iter()
        .any(|r| r.id != g.id && (r.identity == identity || bound.is_some() && r.bound == bound))
    {
        return Err("Duplicate identity");
    }
    c.grants.retain(|r| r.id != g.id);
    c.grants.push(Rule {
        id: if g.id.is_empty() { id() } else { g.id },
        identity,
        bound,
        operator,
        all: g.all,
        projects: g.projects,
        epoch: id(),
    });
    Ok(())
}
impl Pending {
    pub fn bind(
        &mut self,
        c: &mut Card,
        p: Platform,
        key: &str,
        observed: &str,
        confirm: bool,
    ) -> Result<()> {
        if !self.candidates.iter().any(|x| {
            x.platform == p && x.id == key && x.observed_id == observed && x.expires > now()
        }) {
            return Err("Binding expired");
        }
        if !confirm {
            return Ok(());
        }
        if c.grants
            .iter()
            .any(|r| r.bound.as_deref() == Some(observed))
        {
            return Err("Duplicate identity");
        }
        let rule = c
            .grants
            .iter_mut()
            .find(|r| r.id == key && r.bound.is_none())
            .ok_or("Binding unavailable")?;
        rule.bound = Some(observed.into());
        rule.epoch = id();
        Ok(())
    }
    fn observe(&mut self, p: Platform, r: &Rule, user: &str, t: i64) -> Verdict {
        // A handle that is already bound to another ID is a takeover: show it as a
        // mismatch candidate (observed_id differs from bound_id). `bind` refuses to confirm it.
        let mismatch = r.bound.is_some();
        let already_shown =
            |x: &Candidate| x.id == r.id && x.expires > t && (!mismatch || x.observed_id == user);
        if !self.candidates.iter().any(already_shown) {
            self.candidates.retain(|x| x.id != r.id);
            self.candidates.push(Candidate {
                platform: p,
                id: r.id.clone(),
                observed_id: user.into(),
                expires: t + 300,
            });
        }
        if mismatch {
            Verdict::Deny("identity mismatch", None)
        } else {
            Verdict::Deny("pending confirmation", None)
        }
    }
    fn contact(&mut self, c: &Card, store: &Store, e: &Inbound, t: i64) -> Verdict {
        let key = (e.sender.clone(), e.dm.clone());
        if let Payload::Contact {
            owner,
            phone: number,
            forwarded,
        } = &e.payload
        {
            let valid = self
                .challenges
                .remove(&key)
                .is_some_and(|expiry| expiry > t);
            if valid && owner == &e.sender && !*forwarded {
                if let Ok(n) = phone(number.expose()) {
                    let digest = store.digest(&format!("phone:{n}"));
                    if let Some(r) = c
                        .grants
                        .iter()
                        .find(|r| matches!(&r.identity,Identity::Phone(v) if v==&digest))
                    {
                        return self.observe(Platform::Telegram, r, &e.sender, t);
                    }
                }
            }
            return Verdict::Deny("contact refused", None);
        }
        self.challenges.insert(key, t + 300);
        Verdict::Challenge
    }
    pub fn admit(
        &mut self,
        p: Platform,
        c: &mut Card,
        store: &Store,
        e: &Inbound,
        t: i64,
    ) -> Verdict {
        use Verdict::*;
        let silent = |code| Deny(code, None);
        self.challenges.retain(|_, expiry| *expiry > t);
        if !valid_id(&e.sender)
            || e.dm.is_empty()
            || !valid_id(&e.dm)
            || e.event.is_empty()
            || e.event.len() > 256
            || e.installation != c.installation
            || !e.human
            || !e.private
            || e.peer != e.sender
            || p == Platform::Telegram && e.dm != e.sender
        {
            return silent("unverified DM");
        }
        c.seen.retain(|_, expires| *expires > t);
        let key = store.digest(&format!("event:{}", e.event));
        let secondary = e
            .fingerprint
            .as_ref()
            .map(|s| store.digest(&format!("invocation:{}", s.expose())));
        if p == Platform::Slack && secondary.is_none() {
            return silent("missing invocation");
        }
        if c.seen.contains_key(&key) || secondary.as_ref().is_some_and(|k| c.seen.contains_key(k)) {
            return silent("duplicate");
        }
        if matches!(e.payload, Payload::Ignore) {
            return silent("ignored");
        }
        let rule = c
            .grants
            .iter()
            .find(|r| r.bound.as_ref() == Some(&e.sender))
            .cloned();
        let fresh = e
            .created
            .map_or(p == Platform::Slack, |at| (t - 300..=t + 60).contains(&at));
        if !fresh {
            return Deny(
                "expired",
                rule.map(|_| "Message expired. Send it again.".into()),
            );
        }
        c.users.retain(|_, s| {
            s.selected.is_some()
                || s.denied.is_some_and(|n| n > t - HOUR)
                || s.times.last().is_some_and(|n| *n > t - 60)
        });
        let session = c.users.entry(e.sender.clone()).or_default();
        session.times.retain(|v| *v > t - 60);
        if session.times.len() >= 30 {
            let retry = session.times[0] + 60;
            if session.warned > t || rule.is_none() {
                return silent("rate");
            }
            session.warned = retry;
            return Deny(
                "rate",
                Some(format!("Rate limited. Try again in {}s.", retry - t)),
            );
        }
        session.times.push(t);
        let record_seen = |seen: &mut std::collections::BTreeMap<String, i64>| -> bool {
            if seen.len() > 100_000 {
                return false;
            }
            seen.insert(key, t + 48 * HOUR);
            if let Some(k) = secondary {
                seen.insert(k, t + 48 * HOUR);
            }
            true
        };
        if let Some(r) = rule {
            if matches!(e.payload, Payload::Contact { .. }) {
                return silent("contact ignored");
            }
            if !record_seen(&mut c.seen) {
                return silent("replay capacity");
            }
            return Allow(r);
        }
        if let Some(name) = e.username.as_ref() {
            if let Some(r) = c
                .grants
                .iter()
                .find(|r| matches!(&r.identity,Identity::Handle(s) if s==&handle(name)))
                .cloned()
            {
                if !record_seen(&mut c.seen) {
                    return silent("replay capacity");
                }
                return self.observe(p, &r, &e.sender, t);
            }
        }
        if p == Platform::Telegram
            && c.grants
                .iter()
                .any(|r| matches!(r.identity, Identity::Phone(_)) && r.bound.is_none())
        {
            if matches!(e.payload, Payload::Contact { .. }) {
                if !record_seen(&mut c.seen) {
                    return silent("replay capacity");
                }
                return self.contact(c, store, e, t);
            }
            if session.denied.is_none_or(|last| last <= t - HOUR) {
                if !record_seen(&mut c.seen) {
                    return silent("replay capacity");
                }
                session.denied = Some(t);
                return self.contact(c, store, e, t);
            }
        }
        if session.denied.is_some_and(|v| v > t - HOUR) {
            return silent("unlisted");
        }
        session.denied = Some(t);
        Deny(
            "unlisted",
            Some(format!("Not authorized. Your user ID is {}.", e.sender)),
        )
    }
}
