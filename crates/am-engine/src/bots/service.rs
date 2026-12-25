//! M28 section 1. Single storage owner. The Tokio driver never calls a floor or a keyring.
use super::{
    api::*,
    auth::Pending,
    engine::{self, Lane, Project},
    publish,
    storage::*,
    transport::*,
    Events, Vault,
};
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{
        atomic::Ordering,
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};
pub(super) struct Service {
    pub store: Store,
    pub state: State,
    pub view: ConnectionsView,
    pub lane: Lane,
    pub pending: Pending,
    pub tabs: Vec<Project>,
    pub links: BTreeMap<Platform, Link>,
    pub rt: tokio::runtime::Handle,
    pub epoch: u64,
    pub events: Events,
    pub locks: BTreeMap<Platform, std::fs::File>,
    pub testing: Vec<super::settings::Probe>,
    pub answers: std::collections::HashMap<String, super::receipts::Answer>,
    pub notices: VecDeque<(String, String, String, BotOutcome)>,
    pub backlog: BTreeMap<Platform, VecDeque<Page>>,
}
pub(super) fn failed(events: &Events, why: &str) {
    let mut v = ConnectionsView::default();
    for c in &mut v.cards {
        c.state = BotState::Error {
            reason: why.into(),
            retry_at: None,
        }
    }
    publish(events, BotEvent::Snapshot(v))
}
pub(super) fn run(
    root: PathBuf,
    vault: Vault,
    events: Events,
    lane: Lane,
    rx: Receiver<(u64, BotCommand)>,
) {
    let (store, state) = match Store::open(root, vault) {
        Ok(data) => data,
        Err(e) => return failed(&events, e),
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return failed(&events, "Runtime unavailable");
    };
    let handle = runtime.handle().clone();
    let (tx, stop) = tokio::sync::oneshot::channel();
    let Ok(driver) = std::thread::Builder::new()
        .name("bot-network".into())
        .spawn(move || runtime.block_on(stop))
    else {
        return failed(&events, "Runtime unavailable");
    };
    let mut worker = Service {
        store,
        state,
        view: Default::default(),
        lane,
        pending: Default::default(),
        tabs: vec![],
        links: BTreeMap::new(),
        rt: handle,
        epoch: 0,
        events: events.clone(),
        locks: BTreeMap::new(),
        testing: vec![],
        answers: Default::default(),
        notices: VecDeque::new(),
        backlog: BTreeMap::new(),
    };
    if let Err(e) = worker.work(rx) {
        failed(&events, e)
    }
    drop(worker);
    let _ = tx.send(());
    let _ = driver.join();
}
impl Service {
    fn work(&mut self, rx: Receiver<(u64, BotCommand)>) -> Result<()> {
        if self.current() {
            match self.refresh_projects() {
                Ok(()) | Err("Status unavailable. Try again." | "Busy. Try again.") => {}
                Err(e) => return Err(e),
            }
        }
        let clean = self.clean();
        self.reconnect();
        if let Err(reason) = clean {
            self.cleanup_error(reason)
        }
        self.snapshot();
        let mut check = Instant::now();
        let mut poll = Instant::now();
        let mut previous = self.view.clone();
        loop {
            match rx.recv_timeout(Duration::from_millis(12)) {
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Ok((n, c)) => self.command(n, c)?,
                _ => {}
            }
            self.tests_ready()?;
            if self.current() {
                let progress = (|| -> Result<()> {
                    if check.elapsed() >= Duration::from_millis(500) {
                        self.refresh_projects()?;
                        check = Instant::now()
                    }
                    if !self.links.is_empty() && poll.elapsed() >= Duration::from_millis(80) {
                        self.outcomes()?;
                        poll = Instant::now()
                    }
                    self.pump()
                })();
                // A desktop write fences outstanding floor requests immediately.
                if let Err(e) = progress {
                    if !matches!(e, "Status unavailable. Try again." | "Busy. Try again.") {
                        return Err(e);
                    }
                }
            }
            self.pending.candidates.retain(|v| v.expires > now());
            if previous != self.view || self.view.candidates != self.pending.candidates {
                self.snapshot();
                previous = self.view.clone()
            }
        }
    }
    pub fn current(&self) -> bool {
        self.epoch == self.lane.fence.load(Ordering::Acquire)
    }
    pub(super) fn pump(&mut self) -> Result<()> {
        for _ in 0..2 {
            for p in Platform::ALL {
                if !self.current() {
                    return Ok(());
                }
                let Some(link) = self.links.get_mut(&p) else {
                    continue;
                };
                if link.epoch != self.epoch {
                    continue;
                }
                let buffer = self.backlog.entry(p).or_default();
                while link.tx.capacity() > 0 {
                    let Some(page) = buffer.pop_front() else {
                        break;
                    };
                    if link.tx.try_send(page).is_err() {
                        buffer.clear();
                        break;
                    }
                }
                let Ok(signal) = link.rx.try_recv() else {
                    continue;
                };
                match signal {
                    Signal::State(state) => self.card(p).state = state,
                    Signal::Event(e, ack) => {
                        self.handle(p, &e)?;
                        if e.cursor.is_some() {
                            self.state.card(p).cursor = e.cursor;
                            self.store.save(&self.state)?
                        }
                        let _ = ack.send(());
                    }
                    Signal::Lost => self.audit(row(
                        p,
                        "",
                        BotVerb::Unknown,
                        BotOutcome::Unknown,
                        "receipt uncertain",
                    ))?,
                }
            }
        }
        Ok(())
    }
    pub fn card(&mut self, p: Platform) -> &mut CardView {
        self.view
            .cards
            .iter_mut()
            .find(|c| c.platform == p)
            .unwrap()
    }
    pub fn snapshot(&mut self) {
        self.view.revision = self.state.revision;
        self.view.grants.clear();
        for p in Platform::ALL {
            let c = self.state.card(p);
            let card = self
                .view
                .cards
                .iter_mut()
                .find(|a| a.platform == p)
                .unwrap();
            card.enabled = c.enabled;
            card.configured = c.slot.is_some();
            card.identity = (!c.name.is_empty()).then(|| c.name.clone());
            card.scopes = c.scopes.clone();
            self.view.grants.extend(c.grants.iter().map(|r| r.view(p)));
        }
        self.view.projects = self
            .tabs
            .iter()
            .map(|p| ProjectRef {
                opaque_id: p.key.clone(),
                label: p.label.clone(),
            })
            .collect();
        self.view.candidates = self.pending.candidates.clone();
        publish(&self.events, BotEvent::Snapshot(self.view.clone()));
    }
    pub fn audit(&mut self, row: BotAudit) -> Result<()> {
        self.store.audit(&row)?;
        if row.outcome == BotOutcome::Rejected {
            self.view.attempts.insert(
                0,
                Attempt {
                    platform: row.platform,
                    id: row.sender_id.clone(),
                    time: row.time,
                    reason: row.reason.clone(),
                },
            );
            self.view.attempts.truncate(50)
        }
        self.view.audit.insert(0, row);
        self.view.audit.truncate(128);
        Ok(())
    }
    pub fn refresh_projects(&mut self) -> Result<()> {
        let mut tabs = self.lane.call(self.epoch, engine::projects)?;
        let old = self.state.projects.len();
        for t in &mut tabs {
            t.key = self
                .state
                .projects
                .entry(t.identity.clone())
                .or_insert_with(id)
                .clone()
        }
        let roster = |tabs: &[Project]| {
            tabs.iter()
                .map(|x| (x.floor.clone(), x.key.clone(), x.label.clone()))
                .collect::<Vec<_>>()
        };
        if roster(&self.tabs) != roster(&tabs) || old != self.state.projects.len() {
            for c in self.state.cards.values_mut() {
                for u in c.users.values_mut() {
                    if let Some(k) = &u.selected {
                        let old = self.tabs.iter().find(|a| &a.key == k);
                        if !tabs
                            .iter()
                            .any(|a| &a.key == k && old.is_none_or(|b| b.floor == a.floor))
                        {
                            u.selected = None;
                            u.closed = true
                        }
                    }
                }
            }
            self.state.revision += 1;
            self.store.save(&self.state)?;
            self.tabs = tabs;
            self.snapshot()
        } else {
            self.tabs = tabs
        }
        Ok(())
    }
}
pub(super) fn row(
    p: Platform,
    user: &str,
    verb: BotVerb,
    outcome: BotOutcome,
    reason: &str,
) -> BotAudit {
    BotAudit {
        time: now(),
        platform: p,
        sender_id: if super::auth::valid_id(user) {
            user.into()
        } else {
            "unknown".into()
        },
        verb,
        outcome,
        reason: reason.into(),
        project_id: None,
        agent_id: None,
        item_id: None,
    }
}
