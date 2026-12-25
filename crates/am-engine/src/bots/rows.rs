//! M28 section 7, rows owned by B. Every row runs the real service, the real storage and the real
//! floor lane. Only the platform is a fake: `Tap` replaces the network and records the pages.
use super::{
    api::*,
    auth::*,
    engine::Bridge,
    fixtures::{configured, counters, event, floor, grant, Sandbox},
    service::Service,
    storage::*,
    transport::*,
};
use crate::{
    floor::Floor,
    secrets::{MemoryStore, SecretStore},
};
use am_core::{
    queue::{BotOrigin, Delivery, PauseKind, QueueSource},
    registry::AgentRecord,
};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

/// One poll is at least 1 ms and about 15 ms on Windows; a reply needs a handful of polls.
const QUIET_POLLS: usize = 15;
const GONE: &str = "Project unavailable. Use /projects.";
const NOT_AUTHORIZED: &str = "Not authorized. Your user ID is ";

/// The network side of a platform: events come from a channel, pages go to a channel.
struct Tap {
    incoming: mpsc::Receiver<Inbound>,
    sent: mpsc::Sender<(String, String)>,
}
#[async_trait::async_trait]
impl Adapter for Tap {
    async fn connect(&mut self, _: &Credentials, _: Option<i64>) -> Response<Installation> {
        Ok(Installation {
            id: "bot".into(),
            name: "fixture".into(),
            scopes: vec![],
        })
    }
    async fn next_event(&mut self) -> Response<Inbound> {
        self.incoming.recv().await.ok_or(Failure::Rejected)
    }
    async fn send_page(&mut self, page: &Page) -> Response<()> {
        self.sent
            .try_send((page.dm.clone(), page.text.clone()))
            .map_err(|_| Failure::Network)
    }
}

/// A vault that can refuse deletes, to exercise partial cleanup.
struct Flaky {
    inner: MemoryStore,
    fail_delete: AtomicBool,
}
impl SecretStore for Flaky {
    fn get(&self, account: &str) -> std::result::Result<Option<String>, String> {
        self.inner.get(account)
    }
    fn set(&self, account: &str, value: &str) -> std::result::Result<(), String> {
        self.inner.set(account, value)
    }
    fn delete(&self, account: &str) -> std::result::Result<(), String> {
        if self.fail_delete.load(Ordering::Acquire) {
            return Err("refused".into());
        }
        self.inner.delete(account)
    }
}

fn service(
    root: std::path::PathBuf,
    vault: Arc<dyn SecretStore>,
    rt: &tokio::runtime::Runtime,
    lane: super::engine::Lane,
) -> Service {
    let (store, state) = Store::open(root, vault).unwrap();
    Service {
        store,
        state,
        view: Default::default(),
        lane,
        pending: Default::default(),
        tabs: vec![],
        links: std::collections::BTreeMap::new(),
        rt: rt.handle().clone(),
        epoch: 0,
        events: Default::default(),
        locks: std::collections::BTreeMap::new(),
        testing: vec![],
        answers: Default::default(),
        notices: std::collections::VecDeque::new(),
        backlog: std::collections::BTreeMap::new(),
    }
}

struct Rig {
    svc: Service,
    platform: Platform,
    tx: mpsc::Sender<Inbound>,
    replies: mpsc::Receiver<(String, String)>,
    last_dm: String,
    vault: Arc<dyn SecretStore>,
    stop: Option<std::sync::mpsc::Sender<()>>,
    pump: Option<JoinHandle<()>>,
    rt: tokio::runtime::Runtime,
    dir: Sandbox,
}
impl Drop for Rig {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(pump) = self.pump.take() {
            let _ = pump.join();
        }
    }
}
impl Rig {
    fn new(platform: Platform, projects: &[&str]) -> Self {
        Self::with_vault(platform, projects, Arc::new(MemoryStore::new()))
    }
    fn with_vault(platform: Platform, projects: &[&str], vault: Arc<dyn SecretStore>) -> Self {
        let dir = Sandbox::new();
        let mut floors: Vec<(String, Floor)> = projects
            .iter()
            .map(|name| {
                std::fs::create_dir_all(dir.0.join(name)).unwrap();
                let mut live = floor(dir.0.join(name));
                live.ensure_runtime("lead");
                (live.floor_id.clone(), live)
            })
            .collect();
        let bridge = Arc::new(Bridge::default());
        let lane = bridge.attach(Arc::new(AtomicU64::new(0)));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let svc = service(dir.0.join("storage"), vault.clone(), &rt, lane);
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
        let pump = std::thread::spawn(move || {
            while stop_rx.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty) {
                bridge.pump(&mut floors);
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let (tx, _) = mpsc::channel(1);
        let (_, replies) = mpsc::channel(1);
        let mut rig = Self {
            svc,
            platform,
            tx,
            replies,
            last_dm: String::new(),
            vault,
            stop: Some(stop_tx),
            pump: Some(pump),
            rt,
            dir,
        };
        rig.svc.refresh_projects().unwrap();
        configured(&mut rig.svc.state, platform);
        rig.connect();
        rig
    }
    /// Start a fresh fake transport for the current epoch.
    fn connect(&mut self) {
        let (tx, incoming) = mpsc::channel(128);
        let (sent, replies) = mpsc::channel(128);
        let runner = Runner {
            platform: self.platform,
            credentials: Credentials {
                token: BotSecret::new("fake".into()),
                app_token: None,
                application_id: None,
            },
            installation: "bot".into(),
            cursor: None,
            fence: self.svc.lane.fence.clone(),
            epoch: self.svc.epoch,
        };
        let link = runner.start(self.rt.handle(), Box::new(Tap { incoming, sent }));
        self.svc.links.insert(self.platform, link);
        self.tx = tx;
        self.replies = replies;
    }
    /// Close the service and open it again on the same files and vault.
    fn restart(&mut self) {
        let lane = self.svc.lane.clone();
        let spare = service(
            std::env::temp_dir().join(format!("amn-spare-{}", id())),
            Arc::new(MemoryStore::new()),
            &self.rt,
            lane.clone(),
        );
        drop(std::mem::replace(&mut self.svc, spare));
        self.svc = service(
            self.dir.0.join("storage"),
            self.vault.clone(),
            &self.rt,
            lane,
        );
        self.svc.refresh_projects().unwrap();
        self.connect();
    }
    fn allow(&mut self, user: &str, access: Access, projects: &[usize]) -> String {
        let keys = projects
            .iter()
            .map(|n| self.svc.tabs[*n].key.clone())
            .collect();
        let mut g = grant(self.platform, Principal::UserId(user.into()));
        g.access = access;
        g.all = false;
        g.projects = keys;
        save_rule(&mut self.svc.state, &self.svc.store, g, true).unwrap();
        self.svc
            .state
            .card(self.platform)
            .grants
            .iter()
            .find(|r| r.bound.as_deref() == Some(user))
            .unwrap()
            .id
            .clone()
    }
    fn command(&mut self, cmd: BotCommand) {
        let epoch = self.svc.epoch;
        self.svc.command(epoch, cmd).unwrap();
        self.connect();
    }
    fn wait(&mut self, polls: usize) -> Option<String> {
        for _ in 0..polls {
            self.rt
                .block_on(async { tokio::time::sleep(Duration::from_millis(1)).await });
            self.svc.pump().unwrap();
            if let Ok((dm, text)) = self.replies.try_recv() {
                self.last_dm = dm;
                return Some(text);
            }
        }
        None
    }
    fn say_event(&mut self, e: Inbound) -> Option<String> {
        self.tx.try_send(e).unwrap_or_else(|_| panic!("input full"));
        self.wait(300)
    }
    /// For events that must stay unanswered: a short wait is enough to see a reply.
    fn quiet_event(&mut self, e: Inbound) -> Option<String> {
        self.tx.try_send(e).unwrap_or_else(|_| panic!("input full"));
        self.wait(QUIET_POLLS)
    }
    fn quiet(&mut self, user: &str, line: &str) -> Option<String> {
        self.quiet_event(event(user, line))
    }
    fn say(&mut self, user: &str, line: &str) -> Option<String> {
        self.say_event(event(user, line))
    }
    fn on_floor<T: Send + 'static>(
        &self,
        index: usize,
        f: impl FnOnce(&mut Floor) -> T + Send + 'static,
    ) -> T {
        self.svc
            .lane
            .call(self.svc.epoch, move |floors| f(&mut floors[index].1))
            .unwrap()
    }
    fn counts(&self) -> (usize, usize, usize, usize, usize) {
        self.on_floor(0, |f| counters(f))
    }
    fn add_agent(
        &self,
        id: &str,
        name: &str,
        build: impl FnOnce(&mut AgentRecord) + Send + 'static,
    ) {
        let (id, name) = (id.to_owned(), name.to_owned());
        self.on_floor(0, move |f| {
            let mut record = AgentRecord {
                id: id.clone(),
                name,
                provider: "claude".into(),
                model: "model".into(),
                role: "coder".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
                ..Default::default()
            };
            build(&mut record);
            f.registry.agents.push(record);
            f.ensure_runtime(&id);
        });
    }
}

fn receipt_key(receipt: &str) -> String {
    receipt.split(" · ").nth(2).unwrap().to_owned()
}

#[test]
fn ac_2_1_to_2_3_empty_grants_reject_all_and_every_denial_is_audited() {
    for p in Platform::ALL {
        let mut rig = Rig::new(p, &["example"]);
        let before = rig.counts();
        let first = rig.say("101", "/help").unwrap();
        assert_eq!(first, format!("{NOT_AUTHORIZED}101."));
        for line in [
            "/help",
            "/projects",
            "/agents",
            "/usage",
            "/ask x",
            "/send lead x",
            "/summary",
            "/cancel q-bot-1",
        ] {
            assert_eq!(rig.quiet("101", line), None, "{line}");
        }
        let mut group = event("102", "/help");
        group.private = false;
        let mut other_peer = event("103", "/help");
        other_peer.peer = "999".into();
        let mut machine = event("104", "/help");
        machine.human = false;
        let mut foreign = event("105", "/help");
        foreign.installation = "another-bot".into();
        for e in [group, other_peer, machine, foreign] {
            assert_eq!(rig.quiet_event(e), None);
        }
        assert_eq!(rig.counts(), before);
        let audit = std::fs::read_to_string(rig.dir.0.join("storage/audit.jsonl")).unwrap();
        for sender in ["101", "102", "103", "104", "105"] {
            let row = audit
                .lines()
                .find(|l| l.contains(&format!("\"senderId\":\"{sender}\"")))
                .unwrap_or_else(|| panic!("no audit row for {sender}"));
            assert!(row.contains(&format!("\"platform\":\"{}\"", p.label())));
            assert!(row.contains("\"utc\":") && row.contains("Rejected"));
        }
    }
}

#[test]
fn ac_2_2_own_id_reply_is_once_per_hour_and_survives_restart() {
    let dir = Sandbox::new();
    let vault: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());
    let p = Platform::Discord;
    let at = |time: i64| {
        let mut e = event("101", "/help");
        e.created = Some(time);
        e
    };
    let t = now();
    let mut pending = Pending::default();
    let (store, mut state) = Store::open(dir.0.clone(), vault.clone()).unwrap();
    configured(&mut state, p);
    assert!(matches!(
        pending.admit(p, state.card(p), &store, &at(t), t),
        Verdict::Deny(_, Some(_))
    ));
    store.save(&state).unwrap();
    drop(store);
    let (store, mut state) = Store::open(dir.0.clone(), vault).unwrap();
    assert!(matches!(
        pending.admit(p, state.card(p), &store, &at(t + 3599), t + 3599),
        Verdict::Deny(_, None)
    ));
    assert!(matches!(
        pending.admit(p, state.card(p), &store, &at(t + 3601), t + 3601),
        Verdict::Deny(_, Some(_))
    ));
}

#[test]
fn ac_2_10_every_platform_refuses_unproven_direct_messages() {
    for p in Platform::ALL {
        let dir = Sandbox::new();
        let (store, mut state) = Store::open(dir.0.clone(), Arc::new(MemoryStore::new())).unwrap();
        configured(&mut state, p);
        save_rule(
            &mut state,
            &store,
            grant(p, Principal::UserId("101".into())),
            true,
        )
        .unwrap();
        let mut pending = Pending::default();
        let mut cases = vec![];
        let mut group = event("101", "/help");
        group.private = false;
        cases.push(group);
        let mut stranger_peer = event("101", "/help");
        stranger_peer.peer = "202".into();
        cases.push(stranger_peer);
        let mut machine = event("101", "/help");
        machine.human = false;
        cases.push(machine);
        let mut wrong_bot = event("101", "/help");
        wrong_bot.installation = "other".into();
        cases.push(wrong_bot);
        let mut empty_channel = event("101", "/help");
        empty_channel.dm = String::new();
        cases.push(empty_channel);
        if p == Platform::Telegram {
            let mut other_chat = event("101", "/help");
            other_chat.dm = "-100".into();
            cases.push(other_chat);
        }
        for e in cases {
            let verdict = pending.admit(p, state.card(p), &store, &e, now());
            assert!(matches!(verdict, Verdict::Deny(_, None)), "{p:?}");
        }
        assert!(matches!(
            pending.admit(p, state.card(p), &store, &event("101", "/help"), now()),
            Verdict::Allow(_)
        ));
    }
}

#[test]
fn ac_2_8_view_access_cannot_write_or_see_hidden_projects() {
    let mut rig = Rig::new(Platform::Telegram, &["example", "private"]);
    rig.allow("101", Access::View, &[0]);
    rig.allow("202", Access::View, &[]);
    let list = rig.say("101", "/projects").unwrap();
    assert_eq!(list, "Open projects\n1. example · 0 active");
    for probe in ["/use 2", "/use private", "/use PRIVATE", "/use 0"] {
        assert_eq!(rig.say("101", probe).as_deref(), Some(GONE), "{probe}");
    }
    assert_eq!(
        rig.say("101", "/use example").as_deref(),
        Some("Selected example.")
    );
    let before = rig.counts();
    for write in ["/send lead x", "/ask x", "/summary", "/cancel q-bot-1"] {
        assert_eq!(
            rig.say("101", write).as_deref(),
            Some("Operator access required."),
            "{write}"
        );
    }
    let help = rig.say("101", "/help").unwrap();
    assert!(help.contains("/usage") && !help.contains("/send") && !help.contains("/summary"));
    assert_eq!(rig.counts(), before);
    assert_eq!(
        rig.say("202", "/projects").as_deref(),
        Some("No open projects.")
    );
    assert_eq!(rig.say("202", "/use example").as_deref(), Some(GONE));
}

#[test]
fn ac_2_9_revoking_blocks_callbacks_notices_and_pending_confirmations() {
    let p = Platform::Discord;
    let mut rig = Rig::new(p, &["example"]);
    let operator = rig.allow("101", Access::Operator, &[0]);
    rig.say("101", "/projects").unwrap();
    rig.say("101", "/use 1").unwrap();
    let mut by_name = grant(p, Principal::Username("worker".into()));
    by_name.access = Access::View;
    save_rule(&mut rig.svc.state, &rig.svc.store, by_name, false).unwrap();
    let mut sighting = event("202", "/help");
    sighting.username = Some("Worker".into());
    assert_eq!(rig.quiet_event(sighting), None);
    assert_eq!(rig.svc.pending.candidates.len(), 1);
    let receipt = rig.say("101", "/ask hello").unwrap();
    let key = receipt_key(&receipt);
    let revision = rig.svc.state.revision;
    rig.command(BotCommand::RemoveGrant {
        request_id: 1,
        revision,
        platform: p,
        id: operator,
    });
    assert!(
        rig.svc.pending.candidates.is_empty(),
        "pending binding dies"
    );
    let delivered = key.clone();
    rig.on_floor(0, move |f| {
        let queue = &mut f.rts.get_mut("lead").unwrap().queue;
        queue.mark_delivering(&delivered).unwrap();
        queue
            .items
            .iter_mut()
            .find(|i| i.id == delivered)
            .unwrap()
            .proof = Some("hook".into());
        queue.mark_delivered(&delivered).unwrap();
    });
    rig.svc.outcomes().unwrap();
    assert!(rig.svc.backlog.values().all(|pages| pages.is_empty()));
    assert_eq!(rig.wait(QUIET_POLLS), None, "no notice after revocation");
    assert_eq!(
        rig.say("101", "/agents"),
        Some(format!("{NOT_AUTHORIZED}101."))
    );
}

#[test]
fn username_taken_over_by_another_id_is_a_mismatch_that_cannot_be_confirmed() {
    let p = Platform::Slack;
    let mut rig = Rig::new(p, &["example"]);
    let mut by_name = grant(p, Principal::Username("worker".into()));
    by_name.access = Access::View;
    save_rule(&mut rig.svc.state, &rig.svc.store, by_name, false).unwrap();
    let key = rig.svc.state.card(p).grants[0].id.clone();
    let mut first = event("U100", "/projects");
    first.username = Some("worker".into());
    assert_eq!(rig.quiet_event(first), None);
    let revision = rig.svc.state.revision;
    rig.command(BotCommand::ConfirmBinding {
        request_id: 1,
        revision,
        platform: p,
        id: key.clone(),
        observed_id: "U100".into(),
    });
    assert_eq!(
        rig.svc.state.card(p).grants[0].bound.as_deref(),
        Some("U100")
    );
    let mut taken = event("U200", "/projects");
    taken.username = Some("worker".into());
    assert_eq!(rig.quiet_event(taken), None);
    let candidate = rig.svc.pending.candidates.last().unwrap().clone();
    assert_eq!(candidate.id, key);
    assert_eq!(candidate.observed_id, "U200");
    assert_ne!(
        Some(candidate.observed_id.clone()),
        rig.svc.state.card(p).grants[0].bound
    );
    let attempt = rig.svc.view.attempts.first().unwrap();
    assert_eq!(
        (attempt.id.as_str(), attempt.reason.as_str()),
        ("U200", "identity mismatch")
    );
    rig.svc.events.lock().unwrap().clear();
    let revision = rig.svc.state.revision;
    rig.command(BotCommand::ConfirmBinding {
        request_id: 2,
        revision,
        platform: p,
        id: key,
        observed_id: "U200".into(),
    });
    assert!(rig
        .svc
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, BotEvent::Refused { request_id: 2, .. })));
    assert_eq!(
        rig.svc.state.card(p).grants[0].bound.as_deref(),
        Some("U100")
    );
}

#[test]
fn ac_3_1_to_3_3_numbering_selection_isolation_and_restart() {
    let mut rig = Rig::new(Platform::Discord, &["alpha", "beta"]);
    rig.allow("101", Access::View, &[0, 1]);
    rig.allow("202", Access::View, &[0, 1]);
    let order = |rig: &Rig| {
        rig.svc.lane.call(rig.svc.epoch, |fs| {
            fs.iter().map(|f| f.0.clone()).collect::<Vec<_>>()
        })
    };
    let tabs = order(&rig).unwrap();
    assert_eq!(
        rig.say("101", "/projects").as_deref(),
        Some("Open projects\n1. alpha · 0 active\n2. beta · 0 active")
    );
    assert_eq!(rig.say("101", "/use 2").as_deref(), Some("Selected beta."));
    assert!(rig
        .say("101", "/agents")
        .unwrap()
        .starts_with("beta · Agents"));
    assert_eq!(
        rig.say("202", "/agents").as_deref(),
        Some("Choose a project with /projects and /use.")
    );
    assert_eq!(
        rig.say("202", "/use ALPHA").as_deref(),
        Some("Selected alpha.")
    );
    assert!(rig
        .say("101", "/board")
        .unwrap()
        .starts_with("beta · todo 0"));
    assert_eq!(
        order(&rig).unwrap(),
        tabs,
        "no tab was activated or reordered"
    );
    rig.svc.store.save(&rig.svc.state).unwrap();
    rig.restart();
    assert!(rig
        .say("101", "/agents")
        .unwrap()
        .starts_with("beta · Agents"));
    assert!(rig
        .say("202", "/agents")
        .unwrap()
        .starts_with("alpha · Agents"));
}

#[test]
fn ac_3_4_and_3_5_closed_selection_and_duplicate_names() {
    let mut rig = Rig::new(Platform::Telegram, &["solo", "a/example", "b/example"]);
    rig.allow("101", Access::View, &[0, 1, 2]);
    rig.say("101", "/projects").unwrap();
    assert_eq!(rig.say("101", "/use 1").as_deref(), Some("Selected solo."));
    let several = rig.say("101", "/use example").unwrap();
    assert_eq!(
        several,
        "Several projects match.\n2. example · 0 active\n3. example · 0 active"
    );
    assert!(rig
        .say("101", "/agents")
        .unwrap()
        .starts_with("solo · Agents"));
    rig.on_floor(0, |f| f.bot_identity = None);
    assert_eq!(
        rig.say("101", "/agents").as_deref(),
        Some("Selected project closed. Choose again with /projects and /use.")
    );
    assert_eq!(
        rig.say("101", "/agents").as_deref(),
        Some("Choose a project with /projects and /use."),
        "never falls back to another open project"
    );
    let list = rig.say("101", "/projects").unwrap();
    assert!(list.contains("1. example") && list.contains("2. example"));
}

#[test]
fn ac_4_1_to_4_7_queries_match_the_floor_and_hide_unsafe_text() {
    let mut rig = Rig::new(Platform::Telegram, &["example"]);
    rig.allow("101", Access::View, &[0]);
    rig.add_agent("worker", "Worker One", |_| {});
    rig.add_agent("tmp1", "Helper", |r| r.is_temp = true);
    rig.add_agent("job1", "Reviewer job", |r| r.duty = "ai-job".into());
    rig.add_agent("old", "Retired", |r| r.archived = true);
    rig.add_agent("evil", r"D:\secret\dir", |r| {
        r.role = "token=abc123".into();
        r.goal = "password hunter2".into();
    });
    rig.on_floor(0, |f| {
        let cards = serde_json::json!([
            {"id": "AMN-1", "title": "Plan", "status": "todo"},
            {"id": "AMN-2", "title": "Ship it", "status": "doing", "assignee": "worker"},
            {"id": "AMN-3", "title": "Wait", "status": "blocked", "assignee": "tmp1"},
            {"id": "AMN-4", "title": "Done", "status": "done"},
        ]);
        f.board.last_view = Some(crate::BoardView {
            cards: serde_json::from_value(cards).unwrap(),
            key_prefix: "AMN".into(),
            next_ticket: 5,
            asks: vec![],
            open_asks: 0,
            error: None,
        });
    });
    rig.say("101", "/projects").unwrap();
    rig.say("101", "/use 1").unwrap();
    let expected = rig.on_floor(0, |f| {
        f.view()
            .agents
            .into_iter()
            .filter(|a| !a.record.archived)
            .map(|a| a.record.id)
            .collect::<Vec<_>>()
    });
    assert!(expected.len() >= 5 && !expected.contains(&"old".to_string()));
    let agents = rig.say("101", "/agents").unwrap();
    let usage = rig.say("101", "/usage").unwrap();
    for id in &expected {
        assert_eq!(agents.matches(&format!("({id})")).count(), 1, "{id}");
        assert_eq!(usage.matches(&format!("({id})")).count(), 1, "{id}");
    }
    assert!(!agents.contains("(old)") && !agents.contains("Retired"));
    assert!(usage.lines().skip(1).all(|row| row.ends_with("· n/a")));
    let detail = rig.say("101", "/agent worker one").unwrap();
    assert!(detail.contains("Card AMN-2 · Ship it · doing"), "{detail}");
    assert!(
        detail.contains("Tokens n/a · estimated cost n/a"),
        "{detail}"
    );
    let board = rig.say("101", "/board").unwrap();
    assert!(board.starts_with("example · todo 1 · doing 1 · blocked 1 · done 1"));
    let rows: Vec<_> = board.lines().skip(1).collect();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].contains("AMN-2 · doing") && rows[1].contains("AMN-3 · blocked"));
    assert!(rig
        .say("101", "/limits")
        .unwrap()
        .starts_with("example · Provider limits"));
    let queue = rig.say("101", "/queue worker").unwrap();
    assert_eq!(queue, "Queue empty for Worker One in example.");
    // A change on the floor shows in the very next answer: nothing is cached.
    rig.add_agent("late", "Latecomer", |_| {});
    assert!(rig.say("101", "/agents").unwrap().contains("(late)"));
    // Canaries never leave the app, in any query.
    let mut seen = String::new();
    for line in [
        "/agents",
        "/usage",
        "/agent evil",
        "/board",
        "/limits",
        "/queue evil",
        "/help",
    ] {
        seen.push_str(&rig.say("101", line).unwrap_or_default());
    }
    for canary in ["abc123", "hunter2", "secret", r"D:\"] {
        assert!(!seen.contains(canary), "{canary} leaked");
    }
    assert!(seen.contains("[withheld for privacy]"));
}

#[test]
fn ac_4_5_a_page_older_than_ten_seconds_is_replaced_by_a_stale_notice() {
    let p = Platform::Telegram;
    let mut rig = Rig::new(p, &["example"]);
    rig.svc
        .send(p, "101", None, "old data".into(), false)
        .unwrap();
    for page in rig.svc.backlog.get_mut(&p).unwrap() {
        page.stamp = Instant::now()
            .checked_sub(Duration::from_secs(11))
            .expect("clock is older than eleven seconds");
    }
    assert_eq!(
        rig.wait(120).as_deref(),
        Some("Status unavailable. Try again.")
    );
    assert_eq!(rig.wait(QUIET_POLLS), None);
}

#[test]
fn ac_5_1_to_5_9_submission_queue_and_cancel() {
    let p = Platform::Telegram;
    let mut rig = Rig::new(p, &["example"]);
    rig.allow("101", Access::Operator, &[0]);
    rig.allow("202", Access::Operator, &[0]);
    rig.add_agent("worker", "Worker One", |_| {});
    rig.add_agent("old", "Retired", |r| r.archived = true);
    for user in ["101", "202"] {
        rig.say(user, "/projects").unwrap();
        rig.say(user, "/use 1").unwrap();
    }
    let first = rig.say("101", "/ask first").unwrap();
    assert!(first.starts_with("example · Orchestrator · q-bot-") && first.ends_with(" · queued."));
    let second = rig.say("101", "/ask second").unwrap();
    assert!(second.ends_with("· waiting behind 1 items."), "{second}");
    let (first_key, second_key) = (receipt_key(&first), receipt_key(&second));
    let sent = rig.say("101", "/send worker third").unwrap();
    assert!(sent.starts_with("example · Worker One · q-bot-") && sent.ends_with(" · queued."));
    let items = rig.on_floor(0, |f| {
        let lead = f.rts["lead"].queue.items.clone();
        let worker = f.rts["worker"].queue.items.clone();
        (lead, worker)
    });
    let (lead, worker) = items;
    assert_eq!(
        lead.iter().map(|i| i.id.clone()).collect::<Vec<_>>(),
        [first_key.clone(), second_key.clone()],
        "/ask goes to lead only, in order"
    );
    assert_eq!(worker.len(), 1);
    for item in lead.iter().chain(&worker) {
        let text = item.text.as_deref().unwrap();
        assert!(text
            .starts_with("[Telegram user 101]\nPost your answer to user with in_reply_to set to "));
        assert_eq!(item.source, QueueSource::User);
        assert_eq!(item.delivery, Delivery::Idle);
        assert!(item.attachments.is_empty() && item.prd_id.is_none());
        assert_eq!(
            item.bot_origin,
            Some(BotOrigin {
                platform: "telegram".into(),
                sender_id: "101".into()
            })
        );
    }
    // Paused queue.
    rig.on_floor(0, |f| {
        f.rts
            .get_mut("worker")
            .unwrap()
            .queue
            .add_pause(PauseKind::User, None, None)
    });
    assert!(rig
        .say("101", "/send worker fourth")
        .unwrap()
        .ends_with("· paused."));
    // Unknown, archived and ambiguous names show the eligible agents and add nothing.
    let before = rig.counts();
    for name in ["nobody", "old", "WORKER ONE x"] {
        let reply = rig.say("101", &format!("/send {name} body")).unwrap();
        assert!(
            reply.starts_with("Agent unavailable. Valid agents\n"),
            "{reply}"
        );
        assert!(reply.contains("Orchestrator (lead)") && reply.contains("Worker One (worker)"));
        assert!(!reply.contains("Retired"));
    }
    assert_eq!(rig.counts(), before);
    // The same event twice makes one item.
    let mut replay = event("101", "/ask once");
    replay.event = "fixed-event".into();
    replay.fingerprint = Some(BotSecret::new("fixed-fingerprint".into()));
    let again = Inbound {
        fingerprint: Some(BotSecret::new("fixed-fingerprint".into())),
        event: "fixed-event".into(),
        ..event("101", "/ask once")
    };
    assert!(rig.say_event(replay).is_some());
    let count = rig.counts().0;
    assert_eq!(rig.quiet_event(again), None);
    assert_eq!(rig.counts().0, count);
    // Cancel: own queued items only.
    let listing = rig.say("202", "/queue lead").unwrap();
    assert!(listing.contains(&first_key) && listing.contains("other") && !listing.contains("you"));
    assert!(
        !listing.contains("first") && !listing.contains("second"),
        "no bodies"
    );
    assert!(rig.say("101", "/queue lead").unwrap().contains("you"));
    assert_eq!(
        rig.say("202", &format!("/cancel {first_key}")).as_deref(),
        Some("Item unavailable.")
    );
    let busy = second_key.clone();
    rig.on_floor(0, move |f| {
        f.rts
            .get_mut("lead")
            .unwrap()
            .queue
            .mark_delivering(&busy)
            .unwrap()
    });
    assert_eq!(
        rig.say("101", &format!("/cancel {second_key}")).as_deref(),
        Some("Item unavailable."),
        "an item being delivered cannot be cancelled"
    );
    assert_eq!(
        rig.say("101", &format!("/cancel {first_key}")).as_deref(),
        Some(format!("Cancelled {first_key} for Orchestrator in example.").as_str())
    );
}

#[test]
fn ac_1_4_an_old_generation_cannot_enqueue_or_reply() {
    let p = Platform::Telegram;
    let mut rig = Rig::new(p, &["example"]);
    rig.allow("101", Access::Operator, &[0]);
    rig.say("101", "/projects").unwrap();
    rig.say("101", "/use 1").unwrap();
    let before = rig.counts();
    // A desktop write is admitted while a command is still in the transport.
    rig.svc.lane.fence.store(1, Ordering::Release);
    rig.tx.try_send(event("101", "/ask stale")).unwrap();
    let revision = rig.svc.state.revision;
    rig.svc
        .command(
            1,
            BotCommand::Enable {
                request_id: 9,
                revision,
                platform: p,
                enabled: false,
            },
        )
        .unwrap();
    assert!(rig.svc.links.is_empty(), "old transport is closed");
    assert_eq!(rig.wait(QUIET_POLLS), None);
    assert_eq!(rig.counts(), before);
    // A newer write fences answers that were built for the old generation.
    rig.svc.lane.fence.store(2, Ordering::Release);
    assert!(!rig.svc.current());
    rig.svc.send(p, "101", None, "late".into(), false).unwrap();
    assert!(rig.svc.backlog.values().all(|pages| pages.is_empty()));
}

#[test]
fn ac_1_5_restart_restores_only_enabled_cards() {
    let mut rig = Rig::new(Platform::Discord, &["example"]);
    let credentials = Credentials {
        token: BotSecret::new("fixture-token".into()),
        app_token: None,
        application_id: Some("123".into()),
    };
    let on = configured(&mut rig.svc.state, Platform::Discord);
    on.slot = Some("bot/discord/fixture".into());
    on.application = Some("123".into());
    let slot = on.slot.clone().unwrap();
    rig.svc.store.stage(&slot, &credentials).unwrap();
    let off = configured(&mut rig.svc.state, Platform::Telegram);
    off.enabled = false;
    rig.svc.store.save(&rig.svc.state).unwrap();
    rig.restart();
    assert!(rig.svc.tabs.len() == 1, "tabs are known before cards start");
    rig.svc.reconnect();
    let started: Vec<_> = rig.svc.links.keys().copied().collect();
    assert_eq!(started, [Platform::Discord]);
    assert_eq!(rig.svc.card(Platform::Telegram).state, BotState::Off);
    assert_eq!(rig.svc.card(Platform::Slack).state, BotState::Off);
}

#[test]
fn ac_1_7_remove_deletes_both_slack_slots_and_reports_a_failed_delete() {
    let p = Platform::Slack;
    let flaky = Arc::new(Flaky {
        inner: MemoryStore::new(),
        fail_delete: AtomicBool::new(true),
    });
    let mut rig = Rig::with_vault(p, &["example"], flaky.clone());
    let card = configured(&mut rig.svc.state, p);
    card.slot = Some("bot/slack/fixture".into());
    let credentials = Credentials {
        token: BotSecret::new("bot-canary".into()),
        app_token: Some(BotSecret::new("app-canary".into())),
        application_id: None,
    };
    rig.svc
        .store
        .stage("bot/slack/fixture", &credentials)
        .unwrap();
    rig.svc.store.save(&rig.svc.state).unwrap();
    let revision = rig.svc.state.revision;
    rig.command(BotCommand::Remove {
        request_id: 5,
        revision,
        platform: p,
    });
    let events = std::mem::take(&mut *rig.svc.events.lock().unwrap());
    assert!(events.iter().any(|e| matches!(e,
        BotEvent::Refused { request_id: 5, reason } if reason == "Credential cleanup failed")));
    assert_eq!(rig.svc.state.cleanup, ["bot/slack/fixture"]);
    assert!(matches!(rig.svc.card(p).state, BotState::Error { .. }));
    assert!(rig.svc.links.contains_key(&p) || rig.svc.links.is_empty());
    flaky.fail_delete.store(false, Ordering::Release);
    rig.svc.clean().unwrap();
    assert!(rig.svc.state.cleanup.is_empty());
    for kind in ["token", "app"] {
        assert_eq!(
            flaky.get(&format!("bot/slack/fixture/{kind}")).unwrap(),
            None
        );
    }
}

#[test]
fn ac_5_6_and_5_8_restart_deduplicates_a_full_size_prompt() {
    let mut rig = Rig::new(Platform::Telegram, &["example"]);
    rig.allow("101", Access::Operator, &[0]);
    rig.say("101", "/projects").unwrap();
    rig.say("101", "/use 1").unwrap();
    let text = "é".repeat(2000);
    let before = rig.counts();
    for tail in ["x", "é"] {
        assert_eq!(
            rig.say("101", &format!("/ask {text}{tail}")).as_deref(),
            Some("Prompt limit is 4000 UTF-8 bytes.")
        );
    }
    assert_eq!(rig.counts(), before);
    let line = format!("/ask {text}");
    let duplicate = || Inbound {
        event: "restart-replay".into(),
        ..event("101", &line)
    };
    let key = receipt_key(&rig.say_event(duplicate()).unwrap());
    rig.restart();
    assert_eq!(rig.quiet_event(duplicate()), None);
    rig.on_floor(0, move |f| {
        let queue = &f.rts["lead"].queue;
        assert_eq!(queue.items.len(), 1);
        assert!(queue
            .get(&key)
            .unwrap()
            .text
            .as_ref()
            .unwrap()
            .contains(&text));
    });
}

#[test]
fn ac_5_4_terminal_notices_are_unique_even_after_restart() {
    let p = Platform::Telegram;
    let mut rig = Rig::new(p, &["example"]);
    rig.allow("101", Access::Operator, &[0]);
    rig.say("101", "/projects").unwrap();
    rig.say("101", "/use 1").unwrap();
    let delivered = receipt_key(&rig.say("101", "/ask first").unwrap());
    let failed = receipt_key(&rig.say("101", "/ask second").unwrap());
    let cancelled = receipt_key(&rig.say("101", "/ask third").unwrap());
    let before = rig.counts();
    rig.on_floor(0, move |f| {
        let queue = &mut f.rts.get_mut("lead").unwrap().queue;
        queue.mark_delivering(&delivered).unwrap();
        queue.mark_delivered(&delivered).unwrap();
        queue
            .items
            .iter_mut()
            .find(|i| i.id == delivered)
            .unwrap()
            .proof = Some("screen".into());
        queue.mark_failed(&failed, "private diagnostic").unwrap();
        f.queue_cancel("lead", &cancelled);
    });
    rig.svc.outcomes().unwrap();
    rig.svc.outcomes().unwrap();
    let mut notices = Vec::new();
    for _ in 0..3 {
        notices.push(rig.wait(200).unwrap());
    }
    for suffix in [
        "delivered.",
        "failed: delivery unconfirmed.",
        "failed: cancelled.",
    ] {
        assert_eq!(notices.iter().filter(|s| s.ends_with(suffix)).count(), 1);
    }
    assert_eq!(rig.wait(15), None);
    rig.restart();
    rig.svc.outcomes().unwrap();
    assert_eq!(rig.wait(15), None);
    assert_eq!(rig.counts(), before);
}

#[test]
fn ac_1_6_reconnects_with_backoff_until_a_terminal_error() {
    struct Unstable(u8);
    #[async_trait::async_trait]
    impl Adapter for Unstable {
        async fn connect(&mut self, _: &Credentials, _: Option<i64>) -> Response<Installation> {
            self.0 += 1;
            match self.0 {
                1 | 2 => Err(Failure::Network),
                3 => Ok(Installation {
                    id: "bot".into(),
                    name: "fixture".into(),
                    scopes: vec![],
                }),
                _ => panic!("retried after rejection"),
            }
        }
        async fn next_event(&mut self) -> Response<Inbound> {
            Err(Failure::Rejected)
        }
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    let runner = Runner {
        platform: Platform::Telegram,
        credentials: Credentials {
            token: BotSecret::new("fixture".into()),
            app_token: None,
            application_id: None,
        },
        installation: "bot".into(),
        cursor: None,
        fence: Arc::new(AtomicU64::new(0)),
        epoch: 0,
    };
    let mut link = runner.start(rt.handle(), Box::new(Unstable(0)));
    rt.block_on(async {
        for delay in [1, 2] {
            assert!(matches!(
                link.rx.recv().await,
                Some(Signal::State(BotState::Connecting))
            ));
            assert!(matches!(
                link.rx.recv().await,
                Some(Signal::State(BotState::Error {
                    retry_at: Some(_),
                    ..
                }))
            ));
            let start = tokio::time::Instant::now();
            tokio::time::advance(Duration::from_millis(delay * 1000 - 1)).await;
            assert!(link.rx.try_recv().is_err());
            tokio::time::advance(Duration::from_millis(255)).await;
            tokio::task::yield_now().await;
            assert!(start.elapsed() < Duration::from_secs(delay + 1));
        }
        assert!(matches!(
            link.rx.recv().await,
            Some(Signal::State(BotState::Connecting))
        ));
        assert!(matches!(
            link.rx.recv().await,
            Some(Signal::State(BotState::Connected))
        ));
        assert!(matches!(
            link.rx.recv().await,
            Some(Signal::State(BotState::Error { retry_at: None, .. }))
        ));
        assert!(link.rx.recv().await.is_none());
    });
}

#[test]
fn ac_5_7_bot_prompt_obeys_busy_and_permission_pty_guards() {
    use am_core::AgentState;
    use am_term::{PtySession, SpawnConfig};

    let mut rig = Rig::new(Platform::Telegram, &["example"]);
    rig.allow("101", Access::Operator, &[0]);
    rig.add_agent("worker", "Agent", |a| a.provider = "opencode".into());
    rig.say("101", "/projects").unwrap();
    rig.say("101", "/use 1").unwrap();
    #[cfg(windows)]
    let mut config = SpawnConfig::new("cmd.exe");
    #[cfg(windows)]
    {
        config.args = vec!["/d".into(), "/k".into(), "echo Permission required".into()];
    }
    #[cfg(not(windows))]
    let mut config = SpawnConfig::new("sh");
    #[cfg(not(windows))]
    {
        config.args = vec!["-c".into(), "echo Permission required && exec sh".into()];
    }
    let shell = Arc::new(PtySession::spawn(config).unwrap());
    let start = Instant::now();
    while !shell.text().contains("Permission required") {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(30));
    }
    let session = shell.clone();
    rig.on_floor(0, move |f| {
        let live = f.rts.get_mut("worker").unwrap();
        live.session = Some(session);
        live.ready = true;
        live.state = AgentState::Active;
    });
    assert!(rig
        .say("101", "/send worker held_marker")
        .unwrap()
        .ends_with("queued."));
    rig.on_floor(0, |f| {
        assert_eq!(f.rts["worker"].queue.items[0].delivery, Delivery::Idle);
        assert!(!f.can_deliver("worker"));
        f.try_deliver("worker");
        f.rts.get_mut("worker").unwrap().state = AgentState::Idle;
        assert!(f
            .provider_for("opencode")
            .at_permission_prompt(&f.rts["worker"].session.as_ref().unwrap().text()));
        assert!(!f.can_deliver("worker"));
        f.try_deliver("worker");
        assert!(f.rts["worker"].in_flight.is_none());
        assert_eq!(f.rts["worker"].queue.open_count(), 1);
    });
    assert!(!shell.inject_pending());
    assert!(!shell.text().contains("held_marker"));
    shell.kill();
}

fn submit_for(rig: &mut Rig, user: &str, command: &str) -> (String, String) {
    let key = receipt_key(&rig.say(user, command).unwrap());
    let reply = rig.svc.state.card(rig.platform).routes[&key].reply.clone();
    (key, reply)
}

fn prove(rig: &Rig, key: &str) {
    let key = key.to_owned();
    rig.on_floor(0, move |f| {
        let queue = &mut f.rts.get_mut("lead").unwrap().queue;
        queue.mark_delivering(&key).unwrap();
        queue.items.iter_mut().find(|i| i.id == key).unwrap().proof = Some("hook".into());
        queue.mark_delivered(&key).unwrap();
    });
}
fn desktop(rig: &Rig, floor: usize, who: &str, reply: Option<&str>, text: &str) {
    let reply = reply.map(str::to_owned);
    let who = who.to_owned();
    let body = text.to_owned();
    rig.on_floor(floor, move |f| {
        let file = f.layout.agent(&who).outbox().join(format!("{}.json", id()));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let draft = am_core::message::MessageDraft {
            to: "user".into(),
            act: am_core::message::Act::Inform,
            subject: "Update".into(),
            body: body.clone(),
            work: None,
            in_reply_to: reply,
            attachments: vec![],
            delivery: Delivery::Idle,
        };
        std::fs::write(&file, serde_json::to_vec(&draft).unwrap()).unwrap();
        f.chat_from_agent(&who, &file, draft, 0, false);
        assert_eq!(f.chat.store.posts().last().unwrap().body, body);
    });
}
#[test]
fn ac_6_1_reverse_answers_follow_the_original_dm_after_restart() {
    for p in Platform::ALL {
        let mut rig = Rig::new(p, &["example", "other"]);
        for user in ["101", "202"] {
            rig.allow(user, Access::Operator, &[0, 1]);
            rig.say(user, "/projects").unwrap();
            rig.say(user, "/use 1").unwrap();
        }
        let (first, r1) = submit_for(&mut rig, "101", "/ask first");
        let (second, r2) = submit_for(&mut rig, "202", "/ask second");
        assert_ne!(r1, r2);
        let counts = rig.counts();
        prove(&rig, &first);
        prove(&rig, &second);
        rig.svc.outcomes().unwrap();
        for _ in 0..2 {
            let notice = rig.wait(300).unwrap();
            let dm = if notice.contains(&first) {
                "101"
            } else {
                "202"
            };
            assert_eq!(rig.last_dm, dm);
        }
        rig.restart();
        rig.say("101", "/projects").unwrap();
        rig.say("101", "/use 2").unwrap();
        for (user, reply, body, item) in [
            ("202", &r2, "second reply", &second),
            ("101", &r1, "first reply", &first),
        ] {
            desktop(&rig, 0, "lead", Some(reply), body);
            rig.svc.outcomes().unwrap();
            let answer = rig.wait(300).unwrap();
            assert_eq!(rig.last_dm, user);
            assert!(answer.contains(item) && answer.ends_with(body) && answer.contains("example"));
            assert!(!answer.contains(reply));
            assert_eq!(rig.counts(), counts);
        }
        rig.restart();
        desktop(&rig, 0, "lead", Some(&r1), "duplicate");
        rig.svc.outcomes().unwrap();
        assert_eq!(rig.wait(QUIET_POLLS), None);
    }
}

#[test]
fn ac_6_2_no_fallback_to_sender_selection_or_desktop_thread() {
    let p = Platform::Telegram;
    let mut rig = Rig::new(p, &["example", "other"]);
    let grant = rig.allow("101", Access::Operator, &[0, 1]);
    rig.add_agent("another", "Another", |_| {});
    rig.say("101", "/projects").unwrap();
    rig.say("101", "/use 1").unwrap();
    let (key, reply) = submit_for(&mut rig, "101", "/ask first");
    prove(&rig, &key);
    rig.svc.outcomes().unwrap();
    assert!(rig.wait(300).unwrap().contains("delivered."));
    let before = rig.counts();
    for (floor, agent, id) in [
        (0, "lead", None),
        (0, "lead", Some("00000000000000000000000000000000")),
        (0, "another", Some(reply.as_str())),
        (1, "lead", Some(reply.as_str())),
    ] {
        desktop(&rig, floor, agent, id, "unrelated");
        rig.svc.outcomes().unwrap();
        assert_eq!(rig.wait(QUIET_POLLS), None);
    }
    let revision = rig.svc.state.revision;
    rig.command(BotCommand::RemoveGrant {
        request_id: 43,
        revision,
        platform: p,
        id: grant,
    });
    desktop(&rig, 0, "lead", Some(&reply), "after revoke");
    rig.svc.outcomes().unwrap();
    assert_eq!(rig.wait(QUIET_POLLS), None);
    assert_eq!(rig.counts(), before);
}

#[test]
fn ac_6_3_only_safe_copied_basenames_and_screened_prose() {
    use super::commands::{copied_name, prose, HIDDEN};
    for name in [
        "../a.pdf",
        "C:\\private\\a.txt",
        "a@b.com",
        "unsafe\u{202e}txt",
        "password.csv",
        "suspicious.exe",
        "sub/name.md",
    ] {
        assert_eq!(copied_name(name), HIDDEN);
    }
    assert_eq!(copied_name("minutes.pdf"), "minutes.pdf");
    assert_eq!(prose("normal\nsecond line"), "normal\nsecond line");
    assert_eq!(prose("text\nBearer private"), HIDDEN);
    let p = Platform::Slack;
    let mut rig = Rig::new(p, &["example"]);
    rig.allow("101", Access::Operator, &[0]);
    rig.say("101", "/projects").unwrap();
    rig.say("101", "/use 1").unwrap();
    let (key, reply) = submit_for(&mut rig, "101", "/ask files");
    rig.on_floor(0, move |f| {
        f.bot_reply(
            "lead",
            Some(&reply),
            "attached",
            &["minutes.pdf".into(), "../bad.txt".into()],
        )
    });
    rig.svc.outcomes().unwrap();
    assert_eq!(rig.wait(QUIET_POLLS), None);
    prove(&rig, &key);
    rig.svc.outcomes().unwrap();
    assert!(rig.wait(300).unwrap().contains("delivered."));
    let response = rig.wait(300).unwrap();
    assert!(
        response.contains("minutes.pdf")
            && response.contains(HIDDEN)
            && !response.contains("bad.txt")
    );
}

#[test]
fn ac_7_1_to_7_3_role_help_usage_and_summary_match_everywhere() {
    let view="Commands\n/projects\n/use <number or name>\n/agents\n/agent <name>\n/board\n/limits\n/usage\n/queue <agent>\n/help";
    let operator = view.replace(
        "/help",
        "/send <agent> <text>\n/ask <text>\n/summary\n/cancel <item>\n/help",
    );
    let mut baseline = None;
    for p in Platform::ALL {
        let mut rig = Rig::new(p, &["example"]);
        rig.allow("101", Access::Operator, &[0]);
        rig.allow("202", Access::View, &[0]);
        let start = rig.counts();
        assert_eq!(rig.say("202", "/help").unwrap(), view);
        assert_eq!(rig.say("101", "/help").unwrap(), operator);
        let mut transcript = vec![];
        for (input, expected) in [
            ("/unknown", "Unknown command. Use /help."),
            ("/send \"unfinished text", "Usage: /send <agent> <text>"),
            ("/ask", "Usage: /ask <text>"),
            ("/send worker", "Usage: /send <agent> <text>"),
            ("/summary extra", "Usage: /summary"),
            ("/use", "Usage: /use <number or name>"),
            ("/cancel", "Usage: /cancel <item>"),
            ("/queue", "Usage: /queue <agent>"),
            ("/agent", "Usage: /agent <name>"),
        ] {
            assert_eq!(rig.say("101", input).as_deref(), Some(expected));
            assert_eq!(rig.counts(), start);
        }
        assert_eq!(rig.say("202", "/summary").as_deref(), Some(super::auth::OP));
        for line in [
            "/projects",
            "/use 1",
            "/agents",
            "/board",
            "/limits",
            "/usage",
            "/help",
        ] {
            transcript.push(rig.say("101", line).unwrap());
            assert_eq!(rig.counts(), start);
        }
        let _ = rig.quiet("101", "ordinary text");
        assert_eq!(rig.counts(), start);
        if let Some(base) = &baseline {
            assert_eq!(&transcript, base);
        } else {
            baseline = Some(transcript);
        }
        let (key, _) = submit_for(&mut rig, "101", "/summary");
        rig.on_floor(0, move |f| {
            let item = f.rts["lead"].queue.get(&key).unwrap();
            assert_eq!(item.delivery, Delivery::Idle);
            assert!(item
                .text
                .as_deref()
                .unwrap()
                .contains(super::api::SUMMARY_PROMPT));
        });
        let mut after = start;
        after.0 += 1;
        assert_eq!(rig.counts(), after);
    }
}

#[test]
fn ac_4_6_pages_exact_and_over_boundary_utf16_rows() {
    use super::commands::{pages, prose, HIDDEN};
    let exact = "🌍 ".repeat(590);
    assert_eq!(exact.encode_utf16().count(), 1770);
    let exact_pages = pages(&prose(&exact));
    assert_eq!(exact_pages, vec![exact.clone()]);

    let over = "🌍 ".repeat(591);
    assert_eq!(over.encode_utf16().count(), 1773);
    let over_pages = pages(&prose(&over));
    assert_eq!(over_pages.len(), 2);
    assert!(over_pages[0].starts_with("(1/2)\n") && over_pages[0].contains("🌍"));
    assert!(over_pages[1].starts_with("(2/2)\n") && over_pages[1].contains("🌍"));

    let raw_over = "x".repeat(1771);
    assert_eq!(pages(&raw_over), vec![HIDDEN.to_string()]);
}

#[test]
fn ac_4_4_limits_renders_windows_resets_stale_and_empty_na() {
    use am_core::limits::{LimitStatus, LimitWindowRecord, ProviderLimitRecord};
    use chrono::Utc;

    let mut rig = Rig::new(Platform::Telegram, &["example"]);
    rig.allow("101", Access::Operator, &[0]);
    rig.say("101", "/projects").unwrap();
    rig.say("101", "/use 1").unwrap();
    rig.on_floor(0, |f| {
        let now = Utc::now();
        f.limits.file.providers.insert(
            "claude".into(),
            ProviderLimitRecord {
                provider: "claude".into(),
                status: LimitStatus::Ok,
                plan: None,
                source: None,
                checked_at: Some((now - chrono::Duration::seconds(30)).to_rfc3339()),
                error: None,
                warn_pct: 80,
                pause_pct: 95,
                windows: vec![LimitWindowRecord {
                    group: Some("5h".into()),
                    window: "session".into(),
                    used_pct: 42,
                    resets_at: Some("2026-12-26T00:00:00Z".into()),
                }],
                resume_override_until: None,
            },
        );
        f.limits.file.providers.insert(
            "codex".into(),
            ProviderLimitRecord {
                provider: "codex".into(),
                status: LimitStatus::Ok,
                plan: None,
                source: None,
                checked_at: Some((now - chrono::Duration::seconds(400)).to_rfc3339()),
                error: None,
                warn_pct: 80,
                pause_pct: 95,
                windows: vec![LimitWindowRecord {
                    group: None,
                    window: "weekly".into(),
                    used_pct: 88,
                    resets_at: Some("2026-12-27T12:00:00Z".into()),
                }],
                resume_override_until: None,
            },
        );
        f.limits.file.providers.insert(
            "gemini".into(),
            ProviderLimitRecord {
                provider: "gemini".into(),
                status: LimitStatus::Ok,
                plan: None,
                source: None,
                checked_at: None,
                error: None,
                warn_pct: 80,
                pause_pct: 95,
                windows: vec![],
                resume_override_until: None,
            },
        );
    });
    let claude_reset = LimitWindowRecord {
        group: Some("5h".into()),
        window: "session".into(),
        used_pct: 42,
        resets_at: Some("2026-12-26T00:00:00Z".into()),
    }
    .resets_at_label()
    .unwrap();
    let codex_reset = LimitWindowRecord {
        group: None,
        window: "weekly".into(),
        used_pct: 88,
        resets_at: Some("2026-12-27T12:00:00Z".into()),
    }
    .resets_at_label()
    .unwrap();
    let reply = rig.say("101", "/limits").unwrap();
    assert!(reply.starts_with("example · Provider limits"), "{reply}");
    assert!(
        reply.contains(&format!(
            "claude · 5h session · 42% · resets {claude_reset} · checked "
        )),
        "{reply}"
    );
    assert!(
        !reply
            .lines()
            .find(|l| l.starts_with("claude"))
            .unwrap()
            .contains("stale · "),
        "{reply}"
    );
    assert!(
        reply.contains(&format!(
            "codex · n/a weekly · 88% · resets {codex_reset} · stale · checked "
        )),
        "{reply}"
    );
    assert!(reply.contains("\ngemini · n/a"), "{reply}");
}

#[test]
fn gate_slow_transport_does_not_block_commands_or_queue_admission() {
    struct SlowTap {
        incoming: mpsc::Receiver<Inbound>,
        sent: mpsc::Sender<(String, String)>,
        delay: Duration,
        in_send: Arc<AtomicBool>,
    }
    #[async_trait::async_trait]
    impl Adapter for SlowTap {
        async fn connect(&mut self, _: &Credentials, _: Option<i64>) -> Response<Installation> {
            Ok(Installation {
                id: "bot".into(),
                name: "fixture".into(),
                scopes: vec![],
            })
        }
        async fn next_event(&mut self) -> Response<Inbound> {
            self.incoming.recv().await.ok_or(Failure::Rejected)
        }
        async fn send_page(&mut self, page: &Page) -> Response<()> {
            self.in_send.store(true, Ordering::Release);
            tokio::time::sleep(self.delay).await;
            self.in_send.store(false, Ordering::Release);
            self.sent
                .try_send((page.dm.clone(), page.text.clone()))
                .map_err(|_| Failure::Network)
        }
    }

    let mut rig = Rig::new(Platform::Discord, &["example"]);
    rig.allow("101", Access::Operator, &[0]);
    rig.say("101", "/projects").unwrap();
    rig.say("101", "/use 1").unwrap();

    configured(&mut rig.svc.state, Platform::Telegram);
    let mut tg_grant = grant(Platform::Telegram, Principal::UserId("202".into()));
    tg_grant.all = false;
    tg_grant.projects.push(rig.svc.tabs[0].key.clone());
    save_rule(&mut rig.svc.state, &rig.svc.store, tg_grant, true).unwrap();

    let (tg_tx, incoming) = mpsc::channel(128);
    let (sent, mut tg_replies) = mpsc::channel(128);
    let in_send = Arc::new(AtomicBool::new(false));
    let runner = Runner {
        platform: Platform::Telegram,
        credentials: Credentials {
            token: BotSecret::new("fake".into()),
            app_token: None,
            application_id: None,
        },
        installation: "bot".into(),
        cursor: None,
        fence: rig.svc.lane.fence.clone(),
        epoch: rig.svc.epoch,
    };
    let link = runner.start(
        rig.rt.handle(),
        Box::new(SlowTap {
            incoming,
            sent,
            delay: Duration::from_millis(450),
            in_send: in_send.clone(),
        }),
    );
    rig.svc.links.insert(Platform::Telegram, link);

    // Trigger a slow reply on Telegram and wait until SlowTap::send_page is actively sleeping.
    tg_tx.try_send(event("202", "/projects")).unwrap();
    let wait_slow = Instant::now();
    while !in_send.load(Ordering::Acquire) {
        assert!(wait_slow.elapsed() < Duration::from_secs(2));
        rig.rt
            .block_on(async { tokio::time::sleep(Duration::from_millis(2)).await });
        rig.svc.pump().unwrap();
    }

    // While Telegram's send_page is blocked for 450ms, Discord command processing and queue
    // admission must complete promptly without waiting on the slow transport.
    let fast_start = Instant::now();
    assert!(rig
        .say("101", "/send lead fast-while-tg-slow")
        .unwrap()
        .contains("queued."));
    assert!(
        fast_start.elapsed() < Duration::from_millis(250),
        "slow Telegram send_page blocked Discord queue admission: {:?}",
        fast_start.elapsed()
    );
    assert_eq!(rig.counts().0, 1);

    // Now send another command + prompt on the slow Telegram transport and verify it also
    // completes and admits to the queue once send_page finishes.
    tg_tx.try_send(event("202", "/use 1")).unwrap();
    tg_tx
        .try_send(event("202", "/send lead slow-transport-prompt"))
        .unwrap();

    let mut got = Vec::new();
    let wait_start = Instant::now();
    while got.len() < 3 && wait_start.elapsed() < Duration::from_secs(5) {
        rig.rt
            .block_on(async { tokio::time::sleep(Duration::from_millis(10)).await });
        rig.svc.pump().unwrap();
        while let Ok((_, text)) = tg_replies.try_recv() {
            got.push(text);
        }
    }
    assert_eq!(got.len(), 3, "got: {got:?}");
    assert!(got.iter().any(|t| t.contains("waiting behind 1 items.")));
    assert_eq!(rig.counts().0, 2);
}

#[test]
fn gate_local_commands_produce_zero_work_and_no_pty_write() {
    use am_core::AgentState;
    use am_term::{PtySession, SpawnConfig};

    let mut rig = Rig::new(Platform::Telegram, &["example"]);
    rig.allow("101", Access::Operator, &[0]);

    #[cfg(windows)]
    let mut config = SpawnConfig::new("cmd.exe");
    #[cfg(windows)]
    {
        config.args = vec!["/d".into(), "/k".into(), "echo ready_marker".into()];
    }
    #[cfg(not(windows))]
    let mut config = SpawnConfig::new("sh");
    #[cfg(not(windows))]
    {
        config.args = vec!["-c".into(), "echo ready_marker && exec sh".into()];
    }
    let shell = Arc::new(PtySession::spawn(config).unwrap());
    let start = Instant::now();
    while !shell.text().contains("ready_marker") {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    let baseline_pty = shell.text();
    let session = shell.clone();
    rig.on_floor(0, move |f| {
        let live = f.rts.get_mut("lead").unwrap();
        live.session = Some(session);
        live.ready = true;
        live.state = AgentState::Idle;
    });
    let baseline_counts = rig.counts();

    for cmd in [
        "/projects",
        "/use 1",
        "/agents",
        "/agent lead",
        "/board",
        "/limits",
        "/usage",
        "/queue lead",
        "/help",
    ] {
        let reply = rig.say("101", cmd).unwrap();
        assert!(!reply.is_empty(), "{cmd}");
        assert_eq!(rig.counts(), baseline_counts, "{cmd}");
        assert!(!shell.inject_pending(), "{cmd}");
        assert_eq!(shell.text(), baseline_pty, "{cmd}");
        rig.on_floor(0, move |f| {
            let lead = &f.rts["lead"];
            assert_eq!(lead.state, AgentState::Idle, "{cmd}");
            assert!(lead.in_flight.is_none(), "{cmd}");
            assert!(lead.queue.items.is_empty(), "{cmd}");
            assert!(f.ai_jobs.jobs.is_empty(), "{cmd}");
        });
    }
    shell.kill();
}

#[test]
fn gate_disconnect_reconnect_rejects_stale_and_accepts_fresh_and_socket_mode_live_receipt() {
    let mut rig = Rig::new(Platform::Telegram, &["example"]);
    rig.allow("101", Access::Operator, &[0]);
    rig.say("101", "/projects").unwrap();
    rig.say("101", "/use 1").unwrap();

    let first = event("101", "/send lead first-msg");
    let first_id = first.event.clone();
    rig.tx.try_send(first).unwrap();
    assert!(rig.wait(300).unwrap().contains("queued."));
    let after_first = rig.counts();

    // Simulate disconnect and reconnect.
    rig.connect();

    // Stale event (>5 min old) is rejected with expired notice and zero work.
    let mut stale = event("101", "/send lead stale-msg");
    stale.created = Some(now() - 301);
    rig.tx.try_send(stale).unwrap();
    assert_eq!(
        rig.wait(300).as_deref(),
        Some("Message expired. Send it again.")
    );
    assert_eq!(rig.counts(), after_first);

    // Replayed event id after reconnect is silently dropped.
    let mut replay = event("101", "/send lead replay-msg");
    replay.event = first_id;
    rig.tx.try_send(replay).unwrap();
    assert_eq!(rig.wait(QUIET_POLLS), None);
    assert_eq!(rig.counts(), after_first);

    // Fresh event after reconnect is processed.
    let fresh = event("101", "/send lead fresh-msg");
    rig.tx.try_send(fresh).unwrap();
    let fresh_reply = rig.wait(300).unwrap();
    assert!(
        fresh_reply.contains("q-bot-") && fresh_reply.contains("waiting behind 1 items."),
        "{fresh_reply}"
    );
    assert_eq!(rig.counts().0, after_first.0 + 1);

    // Slack Socket Mode live receipt (created: None per L4) is treated as fresh after reconnect.
    let mut slack = Rig::new(Platform::Slack, &["example"]);
    slack.allow("101", Access::Operator, &[0]);
    slack.say("101", "/projects").unwrap();
    slack.say("101", "/use 1").unwrap();
    slack.connect();
    let mut socket_live = event("101", "/send lead socket-live");
    socket_live.created = None;
    slack.tx.try_send(socket_live).unwrap();
    let slack_reply = slack.wait(300).unwrap();
    assert!(slack_reply.contains("queued."), "{slack_reply}");
    assert_eq!(slack.counts().0, 1);
}
