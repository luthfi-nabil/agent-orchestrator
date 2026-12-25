//! M28 section 2. Only this lane has access to live, tracked floors.
use super::{api::*, commands::field, storage::*};
use crate::{floor::Floor, FloorId};
use am_core::queue::{ItemState, QueueItem, QueueSource};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
type Floors = [(FloorId, Floor)];
type Action = Box<dyn FnOnce(&mut Floors) + Send>;
#[derive(Default)]
pub(crate) struct Bridge {
    jobs: Mutex<Option<mpsc::Receiver<Action>>>,
}
#[derive(Clone)]
pub(super) struct Lane {
    pub tx: SyncSender<Action>,
    pub fence: Arc<AtomicU64>,
}
impl Bridge {
    pub(super) fn attach(&self, fence: Arc<AtomicU64>) -> Lane {
        let (tx, rx) = mpsc::sync_channel(128);
        *self.jobs.lock().unwrap() = Some(rx);
        Lane { tx, fence }
    }
    pub fn pump(&self, floors: &mut Floors) {
        let mut guard = self.jobs.lock().unwrap();
        if let Some(rx) = guard.as_mut() {
            for job in rx.try_iter().take(8) {
                job(floors)
            }
        }
    }
}
impl Lane {
    pub fn call<T: Send + 'static>(
        &self,
        epoch: u64,
        f: impl FnOnce(&mut Floors) -> T + Send + 'static,
    ) -> Result<T> {
        let (tx, rx) = mpsc::sync_channel(1);
        let fence = self.fence.clone();
        let start = Instant::now();
        self.tx
            .try_send(Box::new(move |floors| {
                if epoch == fence.load(Ordering::Acquire)
                    && start.elapsed() < Duration::from_secs(3)
                {
                    let _ = tx.try_send(f(floors));
                }
            }))
            .map_err(|_| "Busy. Try again.")?;
        rx.recv_timeout(Duration::from_secs(4))
            .map_err(|_| "Status unavailable. Try again.")
    }
}
#[derive(Clone)]
pub(super) struct Project {
    pub floor: String,
    pub label: String,
    pub identity: String,
    pub key: String,
    pub active: usize,
}
pub(crate) fn identity(path: &std::path::Path) -> Option<String> {
    let path = path.canonicalize().ok()?;
    let m = path.metadata().ok()?;
    let born = m
        .created()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    #[cfg(unix)]
    let extra = {
        use std::os::unix::fs::MetadataExt;
        format!("{}:{}", m.dev(), m.ino())
    };
    #[cfg(not(unix))]
    let extra = "";
    Some(hash(
        format!("{}:{born}:{extra}", path.to_str()?).as_bytes(),
    ))
}
pub(super) fn projects(floors: &mut Floors) -> Vec<Project> {
    floors
        .iter()
        .filter_map(|(k, f)| {
            let identity = f.bot_identity.clone()?;
            let label = field(f.layout.project().file_name()?.to_str()?);
            let active = f
                .view()
                .agents
                .iter()
                .filter(|a| !a.record.archived && a.state == am_core::AgentState::Active)
                .count();
            Some(Project {
                floor: k.clone(),
                identity,
                key: String::new(),
                label,
                active,
            })
        })
        .collect()
}
pub(super) fn lookup<'a>(floors: &'a mut Floors, project: &Project) -> Option<&'a mut Floor> {
    floors
        .iter_mut()
        .find(|(k, f)| k == &project.floor && f.bot_identity.as_ref() == Some(&project.identity))
        .map(|(_, f)| f)
}
pub(super) fn instance(r: &am_core::registry::AgentRecord) -> String {
    hash(
        format!(
            "{}:{}:{}:{}",
            r.id,
            r.created_at,
            r.provider,
            r.handed_off_at.as_deref().unwrap_or_default()
        )
        .as_bytes(),
    )
}
fn eligible(f: &Floor, agent: &str, write: bool) -> bool {
    f.registry.get(agent).is_some_and(|r| {
        !r.archived
            && (!write
                || (!r.is_app_duty()
                    && r.command.is_none()
                    && r.provider != "custom"
                    && crate::provider_registry::PROVIDER_NAMES.contains(&r.provider.as_str())
                    && !f.teardowns.is_tearing_down(agent)
                    && !f.stops.is_stopping(agent)))
    })
}
pub(super) fn resolve(
    f: &Floor,
    name: &str,
    write: bool,
) -> std::result::Result<(String, String), String> {
    let list: Vec<_> = f
        .registry
        .agents
        .iter()
        .filter(|a| eligible(f, &a.id, write))
        .collect();
    let mut matches = list
        .iter()
        .filter(|r| r.name.to_lowercase() == name.to_lowercase());
    let found = list
        .iter()
        .find(|r| r.id == name)
        .or_else(|| matches.next().filter(|_| matches.next().is_none()));
    if let Some(r) = found {
        return Ok((r.id.clone(), instance(r)));
    }
    if list.is_empty() {
        return Err("No eligible agents.".into());
    }
    let mut msg = "Agent unavailable. Valid agents".to_string();
    for r in list {
        msg.push_str(&format!("\n{} ({})", field(&r.name), field(&r.id)))
    }
    Err(msg)
}
pub(super) fn snapshot(
    f: &Floor,
    v: BotVerb,
    arg: &str,
    label: &str,
    owners: &BTreeMap<String, bool>,
) -> String {
    use BotVerb::*;
    let agents: Vec<_> = f
        .view()
        .agents
        .into_iter()
        .filter(|a| !a.record.archived)
        .collect();
    let mut rows = vec![];
    match v {
        Agents | Usage => {
            if agents.is_empty() {
                return format!("No agents in {label}.");
            }
            rows.push(format!(
                "{label} · {}",
                if v == Usage {
                    "Current tokens"
                } else {
                    "Agents"
                }
            ));
            for a in agents {
                let name = format!("{} ({})", field(&a.record.name), field(&a.record.id));
                rows.push(if v == Usage {
                    format!("{name} · {}", metric(a.tokens))
                } else {
                    format!(
                        "{name} · {} · queue {} · last {}",
                        status(&a),
                        a.queue_len,
                        utc(a.last_active.as_deref())
                    )
                })
            }
        }
        Agent | Queue => {
            let (key, _) = match resolve(f, arg, false) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let Some(a) = agents.iter().find(|a| a.record.id == key) else {
                return "Agent unavailable.".into();
            };
            if v == Agent {
                return detail(f, label, a);
            }
            let name = field(&a.record.name);
            rows.push(format!("{label} · {name} · queue {}", a.queue_len));
            if let Some(rt) = f.rts.get(&key) {
                for i in rt.queue.items.iter().filter(|i| i.state.is_open()) {
                    let age = chrono::DateTime::parse_from_rfc3339(&i.added_at)
                        .map_or("n/a".into(), |d| {
                            format!("{}s", (now() - d.timestamp()).max(0))
                        });
                    let owner = if owners.get(&i.id) == Some(&true) {
                        "you"
                    } else {
                        "other"
                    };
                    rows.push(format!(
                        "{} · {:?} · {:?} · {age} · {owner}",
                        field(&i.id),
                        i.kind,
                        i.state
                    ))
                }
            }
            if rows.len() == 1 {
                return format!("Queue empty for {name} in {label}.");
            }
        }
        Board => return board(f, label),
        Limits => return limits(f, label),
        _ => return "Unknown command. Use /help.".into(),
    }
    rows.join("\n")
}
fn status(a: &crate::AgentView) -> String {
    if a.record.sleeping {
        "sleeping".into()
    } else if !a.running {
        "stopped".into()
    } else {
        format!("{:?}", a.state).to_ascii_lowercase()
    }
}
fn utc(v: Option<&str>) -> String {
    v.and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map_or("n/a".into(), |d| {
            d.to_utc()
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        })
}
fn metric(n: Option<u64>) -> String {
    n.map_or("n/a".into(), |n| n.to_string())
}
fn detail(f: &Floor, label: &str, a: &crate::AgentView) -> String {
    let r = &a.record;
    let card = cards(f)
        .into_iter()
        .find(|c| c.assignee.as_ref() == Some(&r.id))
        .map_or("n/a".into(), |c| {
            format!(
                "{} · {} · {}",
                field(&c.id),
                field(&c.title),
                c.status.as_str()
            )
        });
    let cost = a.cost_usd.map_or("n/a".into(), |x| format!("${x:.2}"));
    let pct = a.context_pct.map_or("n/a".into(), |x| format!("{x:.0}%"));
    let tool = a
        .last_tool
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
        .next()
        .unwrap_or_default();
    format!("{label} · {} ({}) · {}\nQueue {} · last {}\n{} · {} · {}\nCard {card}\nTool {} · context {pct}\nTokens {} · estimated cost {cost}",field(&r.name),field(&r.id),status(a),a.queue_len,utc(a.last_active.as_deref()),field(&r.role),field(&r.provider),field(a.model_detected.as_deref().or(a.model_seen.as_deref()).unwrap_or(&r.model)),field(tool),metric(a.tokens))
}
fn cards(f: &Floor) -> Vec<&am_core::board::Card> {
    use am_core::board::Status::*;
    let mut rows: Vec<_> = f
        .board
        .last_view
        .iter()
        .flat_map(|b| &b.cards)
        .filter(|c| matches!(c.status, Doing | Blocked))
        .collect();
    rows.sort_by_key(|c| (c.status == Blocked, &c.id));
    rows
}
fn board(f: &Floor, label: &str) -> String {
    let counts = am_core::board::Status::ALL.map(|s| {
        f.board
            .last_view
            .iter()
            .flat_map(|b| &b.cards)
            .filter(|c| c.status == s)
            .count()
    });
    let [t, d, b, n] = counts;
    let mut text = format!("{label} · todo {t} · doing {d} · blocked {b} · done {n}");
    for c in cards(f) {
        text.push_str(&format!(
            "\n{} · {} · {} · {}",
            field(&c.id),
            c.status.as_str(),
            field(&c.title),
            field(c.assignee.as_deref().unwrap_or_default())
        ))
    }
    text
}
fn limits(f: &Floor, label: &str) -> String {
    let mut text = format!("{label} · Provider limits");
    for l in f.guard_view().limits {
        let provider = field(&l.provider);
        if l.windows.is_empty() {
            text.push_str(&format!("\n{provider} · n/a"))
        }
        let fresh = match l.read_ago {
            Some(n) => format!(
                "{}checked {}",
                if n > 300 { "stale · " } else { "" },
                chrono::DateTime::from_timestamp(now().saturating_sub_unsigned(n), 0)
                    .map_or("n/a".into(), |d| d
                        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
            ),
            None => "n/a".into(),
        };
        for w in l.windows {
            text.push_str(&format!(
                "\n{provider} · {} {} · {}% · resets {} · {fresh}",
                field(w.group.as_deref().unwrap_or_default()),
                field(&w.window),
                w.used_pct,
                reset_label(w.resets_at.as_deref())
            ))
        }
    }
    text
}
fn reset_label(v: Option<&str>) -> String {
    match v.map(str::trim).filter(|s| !s.is_empty()) {
        None => "n/a".into(),
        Some(s) => chrono::DateTime::parse_from_rfc3339(s).map_or_else(
            |_| field(s),
            |d| {
                d.to_utc()
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
            },
        ),
    }
}

pub(super) fn prepare(
    f: &Floor,
    p: Platform,
    owner: (&str, &str),
    epoch: &str,
    project: &str,
    target: &str,
    body: &str,
) -> std::result::Result<(Route, QueueItem), String> {
    let (user, dm) = owner;
    let (agent, instance) = resolve(f, target, true)?;
    let reply = id();
    let text=format!("{}\nPost your answer to user with in_reply_to set to {reply}.\n<<<remote-{reply}\n{body}\nremote-{reply}>>>",p.queue_label(user));
    let mut item = QueueItem::prompt(QueueSource::User, &text);
    item.id = format!("q-bot-{}", id());
    // A label for the queue view only. Authorization and routing never read it.
    item.bot_origin = Some(am_core::queue::BotOrigin {
        platform: p.label().to_ascii_lowercase(),
        sender_id: user.to_owned(),
    });
    let display = field(&f.registry.get(&agent).unwrap().name);
    let route = Route {
        display,
        user: user.into(),
        dm: dm.into(),
        epoch: epoch.into(),
        project: project.into(),
        agent,
        instance,
        reply,
        digest: hash(text.as_bytes()),
        expires: now() + 86400,
        phase: Phase::Reserved,
    };
    Ok((route, item))
}
fn valid(f: &Floor, r: &Route) -> bool {
    f.registry
        .get(&r.agent)
        .is_some_and(|record| instance(record) == r.instance && !record.archived)
}
pub(super) fn intact(i: &QueueItem, r: &Route) -> bool {
    i.attachments.is_empty()
        && i.prd_id.is_none()
        && i.text
            .as_ref()
            .is_some_and(|s| hash(s.as_bytes()) == r.digest)
}
pub(super) fn enqueue(f: &mut Floor, r: &Route, item: QueueItem, p: Platform) -> Result<String> {
    use am_core::eventlog::EventKind;
    let agent = &r.agent;
    if !valid(f, r) || !eligible(f, agent, true) || !intact(&item, r) {
        return Err("Agent unavailable.");
    }
    f.ensure_runtime(agent);
    let rt = f.rts.get_mut(agent).ok_or("Agent unavailable.")?;
    let mut queue = rt.queue.clone();
    let ahead = queue.open_count();
    let item_id = queue.add(item).map_err(|_| "Queue unavailable.")?;
    queue.remove_pause(am_core::queue::PauseKind::Cancelled);
    let state = if queue.is_paused() {
        "paused".into()
    } else if ahead > 0 {
        format!("waiting behind {ahead} items")
    } else {
        "queued".into()
    };
    queue
        .save(&f.layout, agent)
        .map_err(|_| "Queue unavailable.")?;
    rt.queue = queue;
    f.qdirty.insert(agent.clone());
    f.log(EventKind::QueueAdd,Some(agent),serde_json::json!({"item":item_id,"source":"user","kind":"prompt","sender":p.queue_label(&r.user)}));
    f.try_wake_for_work(agent, "user-send", true);
    Ok(state)
}
pub(super) fn cancel(f: &mut Floor, r: &Route, key: &str) -> Result<()> {
    let err = "Item unavailable.";
    if !valid(f, r) {
        return Err(err);
    }
    let rt = f.rts.get_mut(&r.agent).ok_or(err)?;
    let item = rt.queue.get(key).ok_or(err)?;
    if item.state != ItemState::Queued || !intact(item, r) {
        return Err(err);
    }
    let mut staged = rt.queue.clone();
    staged.cancel(key).map_err(|_| err)?;
    staged.save(&f.layout, &r.agent).map_err(|_| err)?;
    f.queue_cancel(&r.agent, key);
    Ok(())
}
pub(super) fn recover(f: &mut Floor, r: &Route, key: &str) -> Option<BotOutcome> {
    if !valid(f, r) {
        return Some(BotOutcome::Failed);
    }
    f.ensure_runtime(&r.agent);
    let Some(item) = f.rts.get(&r.agent)?.queue.get(key) else {
        return Some(BotOutcome::Failed);
    };
    if !intact(item, r) {
        return Some(BotOutcome::Cancelled);
    }
    match item.state {
        ItemState::Cancelled => Some(BotOutcome::Cancelled),
        ItemState::Failed => Some(BotOutcome::Failed),
        ItemState::Delivered if item.proof.is_some() => Some(BotOutcome::Delivered),
        _ => None,
    }
}
