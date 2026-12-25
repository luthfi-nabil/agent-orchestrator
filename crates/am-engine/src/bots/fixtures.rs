//! M28 section 7. Network-free fixture using the exact platform driver, vault and live floor lane.
use super::{api::*, auth::*, engine::Bridge, service::Service, storage::*, transport::*};
use crate::{
    floor::Floor,
    secrets::{MemoryStore, SecretStore},
    EngineConfig,
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    path::PathBuf,
    sync::{atomic::AtomicU64, Arc, Mutex},
    time::Duration,
};
use tokio::sync::mpsc;
pub(super) struct Sandbox(pub(super) PathBuf);
impl Sandbox {
    pub(super) fn new() -> Self {
        Self(std::env::temp_dir().join(format!("amn-bot-{}", id())))
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
pub(super) fn event(user: &str, line: &str) -> Inbound {
    Inbound {
        installation: "bot".into(),
        event: id(),
        fingerprint: Some(BotSecret::new(id())),
        created: Some(now()),
        sender: user.into(),
        username: None,
        human: true,
        private: true,
        peer: user.into(),
        dm: user.into(),
        payload: Payload::Command(line.into()),
        cursor: None,
    }
}
pub(super) fn grant(p: Platform, value: Principal) -> Grant {
    Grant {
        id: String::new(),
        platform: p,
        identity: value,
        access: Access::Operator,
        projects: vec![],
        all: true,
        bound_id: None,
    }
}
pub(super) fn configured(state: &mut State, p: Platform) -> &mut Card {
    let c = state.card(p);
    c.installation = "bot".into();
    c.slot = Some(format!("bot/{}/fixture", p.label()));
    c.enabled = true;
    c
}
#[test]
fn locked_sealed_and_rotated_without_secret_names() {
    let d = Sandbox::new();
    let mem = Arc::new(MemoryStore::new());
    let (vault, mut state) = Store::open(d.0.clone(), mem.clone()).unwrap();
    assert!(Store::open(d.0.clone(), mem.clone()).is_err());
    let p = Platform::Slack;
    let c = configured(&mut state, p);
    let slot = c.slot.clone().unwrap();
    let creds = Credentials {
        token: BotSecret::new("marker-one".into()),
        app_token: Some(BotSecret::new("marker-two".into())),
        application_id: None,
    };
    vault.stage(&slot, &creds).unwrap();
    vault.save(&state).unwrap();
    assert!(!vault.guard(&state, "marker-two"));
    assert!(mem.get("secret/bot/Slack/fixture/token").unwrap().is_none());
    let path = d.0.join("connections.json");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("marker"));
    vault.purge(&slot).unwrap();
    assert!(vault.credentials(p, state.card(p)).is_err());
    assert!(mem.get(&format!("{slot}/app")).unwrap().is_none());
    drop(vault);
    std::fs::write(&path, text.replace("true", "false")).unwrap();
    assert!(Store::open(d.0.clone(), mem).is_err())
}
#[test]
fn admission_matrix_and_restart() {
    let d = Sandbox::new();
    let mem = Arc::new(MemoryStore::new());
    let (store, mut s) = Store::open(d.0.clone(), mem.clone()).unwrap();
    let mut pending = Pending::default();
    for p in Platform::ALL {
        let c = configured(&mut s, p);
        let unknown = event("101", "/help");
        assert!(matches!(
            pending.admit(p, c, &store, &unknown, now()),
            Verdict::Deny(_, Some(_))
        ));
        let mut group = event("102", "/help");
        group.private = false;
        assert!(matches!(
            pending.admit(p, c, &store, &group, now()),
            Verdict::Deny(_, None)
        ));
        group.private = true;
        group.peer = "103".into();
        assert!(matches!(
            pending.admit(p, c, &store, &group, now()),
            Verdict::Deny(_, None)
        ));
        let g = grant(p, Principal::UserId("103".into()));
        assert!(save_rule(&mut s, &store, g.clone(), false).is_err());
        save_rule(&mut s, &store, g, true).unwrap();
        let c = s.card(p);
        let t = now();
        let mut a = event("103", "/agents");
        a.created = Some(t - 301);
        assert!(matches!(
            pending.admit(p, c, &store, &a, t),
            Verdict::Deny(_, Some(_))
        ));
        a.event = id();
        a.fingerprint = Some(BotSecret::new(id()));
        a.created = Some(t - 300);
        a.username = Some("new-handle".into());
        assert!(matches!(
            pending.admit(p, c, &store, &a, t),
            Verdict::Allow(_)
        ));
        assert!(matches!(
            pending.admit(p, c, &store, &a, t),
            Verdict::Deny("duplicate", None)
        ));
        for _ in 1..30 {
            assert!(matches!(
                pending.admit(p, c, &store, &event("103", "/help"), t),
                Verdict::Allow(_)
            ))
        }
        assert!(matches!(
            pending.admit(p, c, &store, &event("103", "/help"), t),
            Verdict::Deny(_, Some(_))
        ));
        assert!(matches!(
            pending.admit(p, c, &store, &event("103", "/help"), t),
            Verdict::Deny(_, None)
        ));
        assert!(matches!(
            pending.admit(p, c, &store, &event("103", "/help"), t + 60),
            Verdict::Allow(_)
        ));
    }
    store.save(&s).unwrap();
    drop(store);
    let (store, mut s) = Store::open(d.0.clone(), mem).unwrap();
    for p in Platform::ALL {
        assert!(matches!(
            pending.admit(p, s.card(p), &store, &event("101", "/help"), now()),
            Verdict::Deny(_, None)
        ))
    }
}
#[test]
fn contact_requires_one_use_private_sender_and_local_confirmation() {
    let d = Sandbox::new();
    let (store, mut s) = Store::open(d.0.clone(), Arc::new(MemoryStore::new())).unwrap();
    let p = Platform::Telegram;
    configured(&mut s, p);
    let mut pending = Pending::default();
    save_rule(
        &mut s,
        &store,
        grant(p, Principal::Phone("+12125550100".into())),
        true,
    )
    .unwrap();
    let card = s.card(p);
    let mut e = event("17", "/help");
    for (owner, forwarded) in [("", false), ("18", false), ("17", true), ("17", false)] {
        assert!(matches!(
            pending.admit(p, card, &store, &event("17", "/help"), now()),
            Verdict::Challenge
        ));
        e.event = id();
        e.fingerprint = Some(BotSecret::new(id()));
        e.payload = Payload::Contact {
            owner: owner.into(),
            forwarded,
            phone: BotSecret::new("+12125550100".into()),
        };
        assert!(matches!(
            pending.admit(p, card, &store, &e, now()),
            Verdict::Deny(..)
        ));
        if forwarded || owner != "17" {
            assert!(pending.candidates.is_empty())
        }
        card.users.clear()
    }
    assert_eq!(pending.candidates.len(), 1);
    let key = card.grants[0].id.clone();
    assert!(pending.bind(card, p, &key, "18", true).is_err());
    pending.bind(card, p, &key, "17", true).unwrap();
    assert!(matches!(
        pending.admit(p, card, &store, &event("17", "/help"), now()),
        Verdict::Allow(_)
    ));
    assert!(!format!("{:?}", card.grants[0].view(p)).contains("12125550100"));
}
#[test]
fn rendering_and_help_are_bounded_and_secret_safe() {
    use super::commands::*;
    for s in [
        "https://example.com",
        r"D:\private",
        "\\\\share\\key",
        "/tmp/x",
        "token=abc",
        "@here",
        "\x1b[31m",
        "\u{202e}test",
    ] {
        assert_eq!(field(s), HIDDEN)
    }
    for op in [true, false] {
        let h = help(op);
        assert_eq!(h.contains("/summary"), op);
        assert!(h.contains("/usage"));
        for text in [
            "/help",
            "/board",
            "/usage",
            "/limits",
            "/agents",
            "/projects",
            "/agent worker",
            "/queue worker",
            "/use 1",
        ] {
            assert!(!parse(text, op).unwrap().verb.submits_prompt())
        }
    }
    assert_eq!(parse("/summary", true).unwrap().body, SUMMARY_PROMPT);
    assert!(parse("/ask \x1b[5m", true).is_err());
    assert!(parse(&format!("/ask {}", "x".repeat(4000)), true).is_ok());
    assert!(parse(&format!("/ask {}", "x".repeat(4001)), true).is_err());
    assert!(parse(&format!("/ask {}", "\u{1f310}".repeat(1001)), true).is_err());
    assert!(parse("/send \"two words\" body", true).is_ok());
    let input = (0..800)
        .map(|i| format!("row-{i} {}", "\u{1f310}".repeat(16)))
        .collect::<Vec<_>>();
    let parts = pages(&input.join("\n"));
    assert!(parts.iter().all(|p| p.encode_utf16().count() <= 1800));
    assert_eq!(
        parts
            .iter()
            .flat_map(|s| s.lines().skip(1))
            .collect::<Vec<_>>(),
        input
    )
}

struct Fake {
    incoming: mpsc::Receiver<Inbound>,
    sent: mpsc::Sender<String>,
}
#[async_trait::async_trait]
impl Adapter for Fake {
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
        assert_eq!(page.dm, "101");
        self.sent
            .try_send(page.text.clone())
            .map_err(|_| Failure::Network)
    }
}
pub(super) fn floor(path: PathBuf) -> Floor {
    let cfg = EngineConfig {
        start_sessions: false,
        poll_limits: false,
        ..Default::default()
    };
    let mut f = Floor::open(
        id(),
        path.clone(),
        cfg,
        Arc::new(|_| {}),
        Arc::new(Mutex::new(HashMap::new())),
        Arc::default(),
        false,
    )
    .unwrap();
    f.bot_identity = super::engine::identity(&path);
    f
}
pub(super) fn fixture(
    root: PathBuf,
    rt: &tokio::runtime::Runtime,
    lane: super::engine::Lane,
) -> Service {
    let (store, state) = Store::open(root, Arc::new(MemoryStore::new())).unwrap();
    Service {
        store,
        state,
        view: Default::default(),
        lane,
        pending: Default::default(),
        tabs: vec![],
        links: BTreeMap::new(),
        rt: rt.handle().clone(),
        epoch: 0,
        events: Default::default(),
        locks: BTreeMap::new(),
        testing: vec![],
        answers: Default::default(),
        notices: VecDeque::new(),
        backlog: BTreeMap::new(),
    }
}
pub(super) fn counters(f: &Floor) -> (usize, usize, usize, usize, usize) {
    (
        f.rts.values().map(|v| v.queue.items.len()).sum(),
        f.rts.values().filter(|r| r.session.is_some()).count(),
        f.rts.values().filter(|r| r.in_flight.is_some()).count(),
        f.registry.agents.len(),
        f.ai_jobs.jobs.len(),
    )
}
#[test]
fn all_platforms_answer_locally_and_only_submissions_append_once() {
    for p in Platform::ALL {
        let d = Sandbox::new();
        let mut live = floor(d.0.join("example"));
        live.ensure_runtime("lead");
        let mut hidden = floor(d.0.join("private"));
        hidden.registry.agents.clear();
        let mut floors = [
            (live.floor_id.clone(), live),
            (hidden.floor_id.clone(), hidden),
        ];
        let bridge = Arc::new(Bridge::default());
        let lane = bridge.attach(Arc::new(AtomicU64::new(0)));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut s = fixture(d.0.join("storage"), &rt, lane);
        std::thread::scope(|scope| {
            let (done, stop) = std::sync::mpsc::channel::<()>();
            let floors = &mut floors;
            scope.spawn(move || {
                while stop.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty) {
                    bridge.pump(floors);
                    std::thread::sleep(Duration::from_millis(1))
                }
            });
            s.refresh_projects().unwrap();
            let c = configured(&mut s.state, p);
            let mut g = grant(p, Principal::UserId("101".into()));
            g.all = false;
            g.projects.push(s.tabs[0].key.clone());
            let runner = Runner {
                platform: p,
                credentials: Credentials {
                    token: BotSecret::new("fake".into()),
                    app_token: None,
                    application_id: None,
                },
                installation: c.installation.clone(),
                cursor: None,
                fence: s.lane.fence.clone(),
                epoch: 0,
            };
            save_rule(&mut s.state, &s.store, g, true).unwrap();
            let (tx, rx) = mpsc::channel(128);
            let (out, mut replies) = mpsc::channel(128);
            let link = runner.start(
                rt.handle(),
                Box::new(Fake {
                    incoming: rx,
                    sent: out,
                }),
            );
            s.links.insert(p, link);
            let lane = s.lane.clone();
            let counts = || lane.call(0, |fs| counters(&fs[0].1)).unwrap();
            let before = counts();
            let mut query = |line: &str| -> String {
                tx.try_send(event("101", line))
                    .unwrap_or_else(|_| panic!("input full"));
                for _ in 0..200 {
                    rt.block_on(async { tokio::time::sleep(Duration::from_millis(1)).await });
                    s.pump().unwrap();
                    if let Ok(text) = replies.try_recv() {
                        return text;
                    }
                }
                panic!("no reply for {line}")
            };
            let list = query("/projects");
            assert!(list.contains("example") && !list.contains("private"));
            assert!(query("/use 2").contains("unavailable"));
            assert!(query("/use 1").contains("example"));
            for cmd in [
                "/help",
                "/unknown",
                "/agents",
                "/agent lead",
                "/board",
                "/limits",
                "/usage",
                "/queue lead",
                "/send bogus body",
                "/cancel missing",
                "/send lead",
                "/ask /restart",
            ] {
                let reply = query(cmd);
                assert!(!reply.is_empty(), "{cmd}");
                assert_eq!(counts(), before, "{cmd}")
            }
            let mut n = before;
            for cmd in ["/ask hello", "/send lead another", "/summary"] {
                let receipt = query(cmd);
                n.0 += 1;
                assert_eq!(counts(), n, "{cmd}: {receipt}");
                assert!(receipt.contains("example") && receipt.contains("q-bot-"));
            }
            let q = query("/queue lead");
            assert!(!q.contains("hello") && !q.contains("another"));
            assert_eq!(counts(), n);
            let key = q
                .split_whitespace()
                .find(|x| x.starts_with("q-bot-"))
                .unwrap();
            assert!(query(&format!("/cancel {key}")).contains("Cancelled"));
            assert!(query(&format!("/cancel {key}")).contains("unavailable"));
            assert_eq!(counts(), n);
            let routes = s.state.card(p).routes.clone();
            let mut queued = routes.into_iter().filter(|(_, r)| r.phase == Phase::Queued);
            let (delivered, route) = queued.next().unwrap();
            let (failed, _) = queued.next().unwrap();
            let ticket = delivered.clone();
            let reply = route.reply.clone();
            lane.call(0, move |floors| {
                let f = &mut floors[0].1;
                f.bot_reply("intruder", Some(&reply), "wrong sender", &[]);
                f.bot_reply("lead", Some(&reply), "verified", &[]);
                let rt = f.rts.get_mut("lead").unwrap();
                let queue = &mut rt.queue;
                queue.mark_delivering(&ticket).unwrap();
                queue
                    .items
                    .iter_mut()
                    .find(|x| x.id == ticket)
                    .unwrap()
                    .proof = Some("hook".into());
                queue.mark_delivered(&ticket).unwrap();
                queue.mark_failed(&failed, "private diagnostic").unwrap();
            })
            .unwrap();
            s.outcomes().unwrap();
            let after = counts();
            let buffer = s.backlog.get(&p).unwrap();
            assert_eq!(
                buffer
                    .iter()
                    .filter(|v| v.text.contains("delivered."))
                    .count(),
                1
            );
            assert_eq!(
                buffer.iter().filter(|v| v.text.contains("failed:")).count(),
                1
            );
            assert_eq!(
                buffer
                    .iter()
                    .filter(|v| v.text.contains("verified"))
                    .count(),
                1
            );
            assert!(buffer
                .iter()
                .all(|v| !v.text.contains("diagnostic") && v.dm == "101"));
            let size = buffer.len();
            s.outcomes().unwrap();
            assert_eq!(s.backlog[&p].len(), size);
            assert_eq!(counts(), after);
            drop(done)
        });
        assert!(
            floors[1].1.rts.is_empty()
                || floors[1].1.rts.values().all(|rt| rt.queue.items.is_empty())
        );
        assert_eq!(floors[0].1.rts["lead"].queue.open_count(), 1);
        assert!(floors[0].1.rts["lead"].queue.items.iter().any(|i| i
            .text
            .as_deref()
            .unwrap_or_default()
            .contains(SUMMARY_PROMPT)));
    }
}

#[test]
fn reconnect_policy_and_stale_safety_commands() {
    assert_eq!(
        (0..9)
            .map(|n| Failure::Network.delay(n).unwrap())
            .collect::<Vec<_>>(),
        [1, 2, 4, 8, 16, 32, 60, 60, 60]
    );
    for failure in [
        Failure::Rejected,
        Failure::Conflict,
        Failure::Scope,
        Failure::Configuration,
    ] {
        assert_eq!(failure.delay(1), None)
    }
    assert_eq!(Failure::RetryAfter(450).delay(1), Some(450));
    let d = Sandbox::new();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let bridge = Bridge::default();
    let fence = Arc::new(AtomicU64::new(0));
    let mut s = fixture(d.0.clone(), &rt, bridge.attach(fence.clone()));
    let p = Platform::Slack;
    let credentials = Credentials {
        token: BotSecret::new("first-canary".into()),
        app_token: Some(BotSecret::new("second-canary".into())),
        application_id: None,
    };
    let c = configured(&mut s.state, p);
    let slot = c.slot.clone().unwrap();
    s.store.stage(&slot, &credentials).unwrap();
    s.state.revision = 53;
    s.store.save(&s.state).unwrap();
    s.command(
        0,
        BotCommand::Enable {
            request_id: 2,
            revision: 0,
            platform: p,
            enabled: false,
        },
    )
    .unwrap();
    assert!(!s.state.card(p).enabled);
    for p in Platform::ALL {
        s.state.card(p).enabled = true
    }
    s.command(
        0,
        BotCommand::DisableAll {
            request_id: 3,
            revision: 0,
        },
    )
    .unwrap();
    assert!(s.state.cards.values().all(|c| !c.enabled));
    assert!(s.links.is_empty());
    s.command(
        0,
        BotCommand::Remove {
            request_id: 4,
            revision: s.state.revision,
            platform: p,
        },
    )
    .unwrap();
    assert!(s.store.credentials(p, s.state.card(p)).is_err());
    assert!(s.state.cleanup.is_empty());
    fence.store(1, std::sync::atomic::Ordering::Release);
    assert!(!s.current());
    s.send(p, "101", None, "stale".into(), false).unwrap();
    assert!(s.backlog.values().all(|v| v.is_empty()));
}

#[test]
fn renamed_account_requires_exact_confirmation_and_cannot_be_reassigned() {
    let d = Sandbox::new();
    let (store, mut s) = Store::open(d.0.clone(), Arc::new(MemoryStore::new())).unwrap();
    let p = Platform::Slack;
    configured(&mut s, p);
    let mut pending = Pending::default();
    let mut g = grant(p, Principal::Username("worker".into()));
    g.access = Access::View;
    save_rule(&mut s, &store, g, false).unwrap();
    let c = s.card(p);
    let key = c.grants[0].id.clone();
    let mut e = event("U100", "/help");
    e.username = Some("Worker".into());
    assert!(matches!(
        pending.admit(p, c, &store, &e, now()),
        Verdict::Deny(_, None)
    ));
    assert!(Pending::default().bind(c, p, &key, "U100", true).is_err());
    pending.bind(c, p, &key, "U100", true).unwrap();
    let mut other = event("U200", "/projects");
    other.username = Some("worker".into());
    assert!(matches!(
        pending.admit(p, c, &store, &other, now()),
        Verdict::Deny(_, None)
    ));
    let mut renamed = event("U100", "/ask test");
    renamed.username = Some("new".into());
    let Verdict::Allow(rule) = pending.admit(p, c, &store, &renamed, now()) else {
        panic!("stable id lost")
    };
    for arg in ["/send", "/ask body", "/summary", "/cancel key"] {
        assert_eq!(
            super::commands::parse(arg, rule.operator).err().as_deref(),
            Some(OP)
        )
    }
    c.grants.clear();
    assert!(matches!(
        pending.admit(p, c, &store, &event("U100", "/help"), now()),
        Verdict::Deny(..)
    ));
}
#[test]
fn storage_audit_errors_stop_admission_and_unsafe_roots_are_denied() {
    let d = Sandbox::new();
    let bridge = Bridge::default();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut s = fixture(d.0.join("state"), &rt, bridge.attach(Default::default()));
    let p = Platform::Discord;
    configured(&mut s.state, p);
    std::fs::create_dir(d.0.join("state/audit.jsonl")).unwrap();
    assert!(s.handle(p, &event("42", "/ask hidden-marker")).is_err());
    assert!(s.backlog.is_empty());
    assert!(s.state.card(p).routes.is_empty());
    std::fs::create_dir_all(d.0.join("project/.agentmonitor")).unwrap();
    assert!(Store::open(d.0.join("project/data"), Arc::new(MemoryStore::new())).is_err())
}
#[test]
fn off_rotation_preserves_only_same_installation_and_purges_both_keys() {
    let d = Sandbox::new();
    let bridge = Bridge::default();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut svc = fixture(d.0.join("state"), &rt, bridge.attach(Default::default()));
    let p = Platform::Slack;
    let credentials = || Credentials {
        token: BotSecret::new(id()),
        app_token: Some(BotSecret::new(id())),
        application_id: None,
    };
    let identity = |s: &str| Installation {
        id: s.into(),
        name: "Test".into(),
        scopes: vec!["commands".into()],
    };
    svc.stage(p, credentials(), identity("first")).unwrap();
    let first = svc.state.card(p).clone();
    save_rule(
        &mut svc.state,
        &svc.store,
        grant(p, Principal::UserId("U10".into())),
        true,
    )
    .unwrap();
    svc.stage(p, credentials(), identity("first")).unwrap();
    assert_eq!(svc.state.card(p).grants.len(), 1);
    svc.clean().unwrap();
    assert!(svc.store.credentials(p, &first).is_err());
    svc.stage(p, credentials(), identity("second")).unwrap();
    assert!(svc.state.card(p).grants.is_empty());
    assert!(!svc.state.card(p).enabled);
    assert!(svc.links.is_empty())
}
#[test]
fn s2_unlisted_spammer_cannot_fill_seen_or_rewrite_storage() {
    let d = Sandbox::new();
    let mem = Arc::new(MemoryStore::new());
    let (store, mut s) = Store::open(d.0.clone(), mem.clone()).unwrap();
    let mut pending = Pending::default();
    let p = Platform::Discord;
    configured(&mut s, p);
    save_rule(
        &mut s,
        &store,
        grant(p, Principal::UserId("999".into())),
        true,
    )
    .unwrap();
    let c = s.card(p);
    let t = now();
    // Rate-limited authorized user does not insert into c.seen.
    for _ in 0..30 {
        assert!(matches!(
            pending.admit(p, c, &store, &event("999", "/help"), t),
            Verdict::Allow(_)
        ));
    }
    let seen_after_auth = c.seen.len();
    assert_eq!(seen_after_auth, 60); // 30 events * (event + fingerprint)
    assert!(matches!(
        pending.admit(p, c, &store, &event("999", "/help"), t),
        Verdict::Deny("rate", Some(_))
    ));
    assert_eq!(c.seen.len(), seen_after_auth);

    // Unlisted spammer (many distinct IDs) cannot fill c.seen or trigger replay capacity.
    for i in 0..200 {
        let sender = format!("spammer{i}");
        assert!(matches!(
            pending.admit(p, c, &store, &event(&sender, "/help"), t),
            Verdict::Deny("unlisted", Some(_))
        ));
        assert!(matches!(
            pending.admit(p, c, &store, &event(&sender, "/help"), t),
            Verdict::Deny("unlisted", None)
        ));
    }
    assert_eq!(c.seen.len(), seen_after_auth);
    // Authorized user still succeeds at t + 61 (not blocked by replay capacity).
    assert!(matches!(
        pending.admit(p, c, &store, &event("999", "/help"), t + 61),
        Verdict::Allow(_)
    ));
    drop(store);

    // Service::handle skips connections.json writes for silently denied unlisted senders,
    // while persisting the 1/hr "Not authorized" throttle across restarts.
    let d2 = Sandbox::new();
    let mem2 = Arc::new(MemoryStore::new());
    let bridge = Bridge::default();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (store1, state1) = Store::open(d2.0.join("state"), mem2.clone()).unwrap();
    let mut svc = Service {
        store: store1,
        state: state1,
        view: Default::default(),
        lane: bridge.attach(Default::default()),
        pending: Default::default(),
        tabs: vec![],
        links: BTreeMap::new(),
        rt: rt.handle().clone(),
        epoch: 0,
        events: Default::default(),
        locks: BTreeMap::new(),
        testing: vec![],
        answers: Default::default(),
        notices: VecDeque::new(),
        backlog: BTreeMap::new(),
    };
    configured(&mut svc.state, p);
    svc.store.save(&svc.state).unwrap();
    let conn_path = d2.0.join("state/connections.json");

    // 1st unlisted message: sends "Not authorized" and persists throttle.
    svc.handle(p, &event("555", "/help")).unwrap();
    assert_eq!(svc.backlog.get(&p).map_or(0, VecDeque::len), 1);
    let saved_after_first = std::fs::read(&conn_path).unwrap();

    // 2nd unlisted message within 1 hour: silent denial, no connections.json rewrite.
    std::fs::write(&conn_path, b"sentinel").unwrap();
    svc.handle(p, &event("555", "/help")).unwrap();
    assert_eq!(svc.backlog.get(&p).map_or(0, VecDeque::len), 1);
    assert_eq!(std::fs::read(&conn_path).unwrap(), b"sentinel");

    // Restore valid file and verify 1/hr throttle survives restart.
    std::fs::write(&conn_path, saved_after_first).unwrap();
    drop(svc);
    let (store2, state2) = Store::open(d2.0.join("state"), mem2).unwrap();
    let mut svc2 = Service {
        store: store2,
        state: state2,
        view: Default::default(),
        lane: bridge.attach(Default::default()),
        pending: Default::default(),
        tabs: vec![],
        links: BTreeMap::new(),
        rt: rt.handle().clone(),
        epoch: 0,
        events: Default::default(),
        locks: BTreeMap::new(),
        testing: vec![],
        answers: Default::default(),
        notices: VecDeque::new(),
        backlog: BTreeMap::new(),
    };
    svc2.handle(p, &event("555", "/help")).unwrap();
    assert!(svc2.backlog.is_empty());
}
