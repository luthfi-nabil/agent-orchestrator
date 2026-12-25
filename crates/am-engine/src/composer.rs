//! The composer's attachment store and its send path (milestone 6, plan 3.10; F16.1-F16.5).
//!
//! `Composer` owns the state of the feature: copy jobs running on helper threads and the Steer
//! holds last shown. `Floor` holds one and calls it from `handle` and `tick`; no rule lives in
//! `floor.rs`. Files and images are copied into `agents\<recipient>\attachments\<owner>\`; a
//! folder is passed as a path; the user's originals are never touched; a draft file (a pasted
//! image in the temp folder) is removed once it is copied.

use crate::api::{ComposerEvent, EngineEvent, SteerHold};
use crate::floor::Floor;
use crate::router::APP_SENDER;
use am_core::attachment::{
    check_limits, clean_name, kind_of_file, unique_name, Attachment, AttachmentKind,
    AttachmentLimits, AttachmentRef,
};
use am_core::eventlog::EventKind;
use am_core::layout::LEAD_ID;
use am_core::message::MessageDraft;
use am_core::queue::{Delivery, ItemState, QueueItem, QueueSource};
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// Where the UI writes a pasted image before it is sent (plan 3.10 "Draft files").
pub fn drafts_dir() -> PathBuf {
    std::env::temp_dir().join("AgentMonitor").join("drafts")
}

/// Drafts older than this are removed at engine start (one day).
pub const DRAFT_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// Remove draft files older than `max_age` (one day at app start).
pub fn purge_old_drafts(max_age: std::time::Duration) {
    let Ok(rd) = fs::read_dir(drafts_dir()) else {
        return;
    };
    for e in rd.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > max_age);
        if old {
            let p = e.path();
            if p.is_dir() {
                // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
                let _ = fs::remove_dir_all(&p);
            } else {
                // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
                let _ = fs::remove_file(&p);
            }
        }
    }
}

/// What the composer shows on a chip: kind, size and, when the attachment is refused, why.
#[derive(Debug, Clone, PartialEq)]
pub struct ChipInfo {
    pub path: String,
    pub name: String,
    pub kind: AttachmentKind,
    /// Bytes; `None` for a folder or a missing path.
    pub size: Option<u64>,
    pub refused: Option<String>,
}

/// Look at every path and apply the limits, in order. A refused chip names the reason
/// ("over 25 MB", "more than 10 attachments", "message over 100 MB", "folder not found").
pub fn inspect_attachments(paths: &[String], limits: &AttachmentLimits) -> Vec<ChipInfo> {
    let mut total = 0u64;
    let mut out = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        let path = Path::new(p);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.clone());
        let meta = fs::metadata(path);
        let (kind, size, mut refused) = match &meta {
            Err(_) => (kind_of_file(path), None, Some(not_found(path))),
            Ok(m) if m.is_dir() => (AttachmentKind::Folder, None, None),
            Ok(m) => (kind_of_file(path), Some(m.len()), None),
        };
        if refused.is_none() && i >= limits.max_count {
            refused = check_limits(limits, &vec![(false, 0); i + 1]);
        }
        if refused.is_none() {
            if let Some(s) = size {
                if s > limits.max_file_bytes {
                    refused = check_limits(limits, &[(false, s)]);
                } else if total + s > limits.max_message_bytes {
                    refused = Some(format!(
                        "message over {}",
                        am_core::attachment::limit_text(limits.max_message_bytes)
                    ));
                } else {
                    total += s;
                }
            }
        }
        out.push(ChipInfo {
            path: p.clone(),
            name,
            kind,
            size,
            refused,
        });
    }
    out
}

fn not_found(p: &Path) -> String {
    // The kind of a missing path is unknown; a name without an extension is most likely a folder.
    if p.extension().is_none() {
        "folder not found".into()
    } else {
        "file not found".into()
    }
}

/// An attachment ready to copy.
#[derive(Debug, Clone)]
struct Prepared {
    src: PathBuf,
    name: String,
    kind: AttachmentKind,
    size: Option<u64>,
}

/// Check the paths against the limits; the first refusal names the attachment.
fn prepare(refs: &[AttachmentRef], limits: &AttachmentLimits) -> Result<Vec<Prepared>, String> {
    let paths: Vec<String> = refs.iter().map(|r| r.path.clone()).collect();
    let chips = inspect_attachments(&paths, limits);
    let mut out = Vec::new();
    for (chip, r) in chips.into_iter().zip(refs) {
        if let Some(why) = chip.refused {
            return Err(format!("{}: {why}", chip.name));
        }
        let name = r
            .name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .map(clean_name)
            .unwrap_or_else(|| clean_name(&chip.name));
        out.push(Prepared {
            src: PathBuf::from(&r.path),
            name,
            kind: chip.kind,
            size: chip.size,
        });
    }
    Ok(out)
}

/// Copy into each target folder (one per recipient). On the first error every folder this call
/// created is removed again, so no partial copies stay. Draft sources are removed only when
/// everything is copied.
fn copy_all(items: &[Prepared], targets: &[PathBuf]) -> Result<Vec<Vec<Attachment>>, String> {
    let drafts = drafts_dir();
    let mut created: Vec<PathBuf> = Vec::new();
    let mut result: Vec<Vec<Attachment>> = Vec::new();
    for dir in targets {
        let mut recs = Vec::new();
        for it in items {
            if it.kind == AttachmentKind::Folder {
                recs.push(Attachment {
                    kind: AttachmentKind::Folder,
                    name: it.name.clone(),
                    path: it.src.to_string_lossy().into_owned(),
                    size: None,
                    source: Some(it.src.to_string_lossy().into_owned()),
                });
                continue;
            }
            if !dir.exists() {
                if let Err(e) = fs::create_dir_all(dir) {
                    cleanup(&created);
                    return Err(format!("cannot create {}: {e}", dir.display()));
                }
                created.push(dir.clone());
            }
            let name = unique_name(&it.name, |n| dir.join(n).exists());
            let dest = dir.join(&name);
            if let Err(e) = fs::copy(&it.src, &dest) {
                cleanup(&created);
                return Err(format!("cannot copy {}: {e}", it.src.display()));
            }
            let pasted = it.src.starts_with(&drafts);
            recs.push(Attachment {
                kind: it.kind,
                name,
                path: dest.to_string_lossy().into_owned(),
                size: it.size,
                source: (!pasted).then(|| it.src.to_string_lossy().into_owned()),
            });
        }
        result.push(recs);
    }
    for it in items {
        if it.kind != AttachmentKind::Folder && it.src.starts_with(&drafts) {
            let _ = fs::remove_file(&it.src); // harmless: best effort: purged after a day anyway
        }
    }
    Ok(result)
}

fn cleanup(dirs: &[PathBuf]) {
    for d in dirs {
        let _ = fs::remove_dir_all(d); // harmless: a partial copy; nothing else lives in it
    }
}

type CopyResult = Result<Vec<Vec<Attachment>>, String>;

/// What to do with the copies when the helper thread is done.
pub(crate) enum Job {
    /// A composer message: queue it.
    Add {
        item: Box<QueueItem>,
        steer: bool,
        top: bool,
        wake_note: Option<String>,
    },
    /// An edit: keep `keep`, add the copies, delete the files of `removed`.
    Edit {
        item: String,
        text: String,
        keep: Vec<Attachment>,
        removed: Vec<Attachment>,
    },
    /// An agent's message waiting for its copies; finished by the router.
    Route(Box<crate::router::PendingRoute>),
    /// A chat post waiting for its copies (`chat\attachments\<post id>\`).
    Chat(Box<crate::chat::ChatJob>),
}

pub(crate) struct CopyJob {
    agent: String,
    /// Folders created for this job (removed when the job is dropped without a result).
    dirs: Vec<PathBuf>,
    job: Job,
    rx: Receiver<CopyResult>,
}

/// State of the composer feature, held by `Floor`.
#[derive(Default)]
pub(crate) struct Composer {
    jobs: Vec<CopyJob>,
    /// The Steer hold last shown per agent (a change marks the queue dirty).
    holds: HashMap<String, SteerHold>,
}

impl Composer {
    /// The hold last noted for an agent (for the queue view).
    pub(crate) fn steer_hold_cached(&self, agent: &str) -> Option<SteerHold> {
        self.holds.get(agent).copied()
    }
    /// Queue item ids and message ids whose copies are still being made.
    fn owner_pending(&self, agent: &str, owner: &str) -> bool {
        self.jobs
            .iter()
            .any(|j| j.agent == agent && j.dirs.iter().any(|d| d.ends_with(owner)))
    }
    /// A router file waiting for its copies (so a scan does not start it twice).
    pub(crate) fn route_pending(&self, path: &Path) -> bool {
        self.jobs.iter().any(|j| match &j.job {
            Job::Route(r) => r.path == path,
            Job::Chat(j) => j.outbox_path() == Some(path),
            _ => false,
        })
    }

    pub(crate) fn has_jobs_for(&self, agent: &str) -> bool {
        self.jobs.iter().any(|j| {
            j.agent == agent
                || matches!(&j.job, Job::Route(r) if r.sender == agent)
                || matches!(&j.job, Job::Chat(c) if matches!(c.as_ref(), crate::chat::ChatJob::Agent { sender, .. } if sender == agent))
        })
    }

    pub(crate) fn remove_agent(&mut self, agent: &str) {
        self.holds.remove(agent);
    }
}

fn spawn_copy(items: Vec<Prepared>, targets: Vec<PathBuf>) -> Receiver<CopyResult> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // harmless: the receiver is gone, so nobody is waiting for it
        let _ = tx.send(copy_all(&items, &targets));
    });
    rx
}

impl Floor {
    // ---- Send and Steer (M6-B03) ---------------------------------------------------------------

    pub(crate) fn composer_refuse(&mut self, agent: &str, reason: String, steer: bool) {
        self.emit(EngineEvent::Composer(ComposerEvent::Refused {
            agent: agent.to_owned(),
            reason,
            steer,
        }));
    }

    /// Why a Steer cannot be sent to this agent now, or `None` (plan 3.10 "Steer against the
    /// other rules"). The queue's own pause reasons that block everything refuse it; `constrain`
    /// alone does not.
    pub(crate) fn steer_refusal(&self, agent: &str) -> Option<String> {
        let rec = self.registry.get(agent)?;
        if rec.archived {
            return Some("the agent is archived; restore it first".into());
        }
        if self.teardowns.is_tearing_down(agent) {
            return Some("the agent is tearing down".into());
        }
        let Some(rt) = self.rts.get(agent) else {
            return Some("the agent is not started".into());
        };
        if let Some(why) = &rt.not_logged_in {
            return Some(format!("not logged in: {why}"));
        }
        match &rt.session {
            None => return Some("the agent is not started".into()),
            Some(s) if s.is_exited() => return Some("the agent is stopped".into()),
            Some(_) => {}
        }
        if rt.brief_unconfirmed {
            return Some("the start brief was not confirmed; resend it first".into());
        }
        if self.cancels.is_pending(agent) {
            return Some("a cancel is in progress; wait for it to finish".into());
        }
        if self.is_question_waiting(agent, None) {
            return Some(
                "a question is waiting in the terminal; answer or dismiss it first".into(),
            );
        }
        if rt.queue.blocks_steer() {
            let why = rt
                .queue
                .strongest_pause()
                .map(|k| k.name())
                .unwrap_or("paused");
            return Some(format!("the queue is paused ({why}); resume it first"));
        }
        None
    }

    /// Refusal reason when a Steer targets a sleeping agent whose queue has a steer-blocking
    /// pause (`review-m23c.md` S2).
    pub(crate) fn sleeping_steer_pause_refusal(&self, agent: &str) -> Option<String> {
        let rt = self.rts.get(agent)?;
        if rt.queue.blocks_steer() {
            let why = rt
                .queue
                .strongest_pause()
                .map(|k| k.name())
                .unwrap_or("paused");
            return Some(format!("the queue is paused ({why}); resume it first"));
        }
        None
    }

    /// The composer's Send (`Idle`) and Steer (`Now`).
    pub(crate) fn composer_send(
        &mut self,
        agent: &str,
        text: &str,
        refs: Vec<AttachmentRef>,
        delivery: Delivery,
        top: bool,
        prd_id: Option<String>,
    ) {
        if self.registry.get(agent).is_none() || self.teardowns.is_tearing_down(agent) {
            self.fault(
                "composer.unknown_agent",
                None,
                format!("unknown agent `{agent}`"),
            );
            return;
        }
        self.ensure_runtime(agent);
        let mut delivery = delivery;
        let mut steer = delivery == Delivery::Now;
        let mut wake_note: Option<String> = None;
        if text.trim().is_empty() && refs.is_empty() {
            self.composer_refuse(agent, "nothing to send".into(), steer);
            return;
        }
        if steer {
            if self.is_agent_sleeping(agent) {
                if let Some(why) = self.sleeping_steer_pause_refusal(agent) {
                    self.log(
                        EventKind::Steer,
                        Some(agent),
                        json!({ "source": "user", "outcome": "refused", "reason": &why }),
                    );
                    self.composer_refuse(agent, why, true);
                    return;
                }
                delivery = Delivery::Idle;
                steer = false;
                wake_note = Some("Waking sleeping agent — Steer queued as normal prompt.".into());
            } else if let Some(why) = self.steer_refusal(agent) {
                self.log(
                    EventKind::Steer,
                    Some(agent),
                    json!({ "source": "user", "outcome": "refused", "reason": &why }),
                );
                self.composer_refuse(agent, why, true);
                return;
            }
        }
        let validated_prd_id = if let Some(raw) = prd_id.as_deref().filter(|s| !s.trim().is_empty())
        {
            match self.resolve_targetable_prd(raw) {
                Ok((meta, _)) => Some(meta.id.clone()),
                Err(why) => {
                    self.composer_refuse(agent, why, steer);
                    return;
                }
            }
        } else {
            None
        };
        let limits = self.settings.attachment_limits;
        let prepared = match prepare(&refs, &limits) {
            Ok(p) => p,
            Err(why) => {
                self.composer_refuse(agent, why, steer);
                return;
            }
        };
        let mut item = QueueItem::prompt(QueueSource::User, text);
        item.delivery = delivery;
        item.prd_id = validated_prd_id;
        if !prepared.iter().any(|p| p.kind != AttachmentKind::Folder) {
            // Nothing to copy: folders are passed as paths.
            let recs = match copy_all(&prepared, &[PathBuf::new()]) {
                Ok(mut r) => r.pop().unwrap_or_default(),
                Err(why) => {
                    self.fault(
                        "composer.copy",
                        Some(agent),
                        format!("attachments could not be copied: {why}"),
                    );
                    self.emit(EngineEvent::Composer(ComposerEvent::CopyFailed {
                        agent: agent.to_owned(),
                        reason: why,
                    }));
                    return;
                }
            };
            item.attachments = recs;
            self.finish_add(agent, item, steer, top, wake_note);
            return;
        }
        let dir = self.layout.agent(agent).attachments_of(&item.id);
        let rx = spawn_copy(prepared, vec![dir.clone()]);
        self.composer.jobs.push(CopyJob {
            agent: agent.to_owned(),
            dirs: vec![dir],
            job: Job::Add {
                item: Box::new(item),
                steer,
                top,
                wake_note,
            },
            rx,
        });
    }

    /// The copies are done: put the item into the queue.
    fn finish_add(
        &mut self,
        agent: &str,
        item: QueueItem,
        steer: bool,
        top: bool,
        wake_note: Option<String>,
    ) {
        let owner = item.id.clone();
        let n = item.attachments.len();
        let prd_log = item.prd_id.clone();
        let is_user = item.source == QueueSource::User;
        let history_text = (is_user && item.kind == am_core::queue::QueueKind::Prompt)
            .then(|| item.text.clone())
            .flatten();
        if self.registry.get(agent).is_none() || self.teardowns.is_tearing_down(agent) {
            self.delete_copies(agent, &owner);
            return;
        }
        if steer {
            // The agent may have changed state while the copies were made.
            if let Some(why) = self.steer_refusal(agent) {
                self.delete_copies(agent, &owner);
                self.composer_refuse(agent, why, true);
                return;
            }
            self.add_forced_item(agent, item);
        } else {
            let Some(rt) = self.rts.get_mut(agent) else {
                return;
            };
            match rt.queue.add(item) {
                Ok(id) => {
                    if top {
                        // harmless: the item is already gone or in the state wanted
                        let _ = rt.queue.move_item(&id, am_core::queue::MoveTo::Top);
                    }
                    self.qdirty.insert(agent.to_owned());
                    self.log(
                        EventKind::QueueAdd,
                        Some(agent),
                        json!({ "item": id, "source": "user", "kind": "prompt", "attachments": n, "prd": prd_log }),
                    );
                }
                Err(e) => {
                    self.delete_copies(agent, &owner);
                    self.composer_refuse(agent, e.to_string(), false);
                    return;
                }
            }
        }
        if is_user {
            self.pause_remove(agent, am_core::queue::PauseKind::Cancelled);
        }
        if !steer && is_user {
            self.try_wake_for_work(
                agent,
                if wake_note.is_some() {
                    "user-steer"
                } else {
                    "user-send"
                },
                true,
            );
        }
        if let Some(text) = history_text {
            self.record_prompt_history(agent, &text);
        }
        self.emit(EngineEvent::Composer(ComposerEvent::Queued {
            agent: agent.to_owned(),
            item: owner,
            steer,
            attachments: n,
            wake_note,
        }));
    }

    /// Edit text and attachments of a queued user prompt (F16.5).
    pub(crate) fn composer_edit(
        &mut self,
        agent: &str,
        item: &str,
        text: &str,
        refs: Option<Vec<AttachmentRef>>,
    ) {
        if self.registry.get(agent).is_none() || self.teardowns.is_tearing_down(agent) {
            self.fault(
                "composer.unknown_agent",
                None,
                format!("unknown agent `{agent}`"),
            );
            return;
        }
        self.ensure_runtime(agent);
        let Some(refs) = refs else {
            self.edit_now(agent, item, text, None, vec![]);
            return;
        };
        let current: Vec<Attachment> = self
            .rts
            .get(agent)
            .and_then(|rt| rt.queue.get(item))
            .map(|i| i.attachments.clone())
            .unwrap_or_default();
        let limits = self.settings.attachment_limits;
        let prepared = match prepare(&refs, &limits) {
            Ok(p) => p,
            Err(why) => {
                self.composer_refuse(agent, why, false);
                return;
            }
        };
        let kept = |p: &Prepared| {
            current
                .iter()
                .find(|a| a.path == p.src.to_string_lossy())
                .cloned()
        };
        let mut keep: Vec<Attachment> = vec![];
        let mut fresh: Vec<Prepared> = vec![];
        for p in prepared {
            match kept(&p) {
                Some(a) => keep.push(a),
                None => fresh.push(p),
            }
        }
        let removed: Vec<Attachment> = current
            .iter()
            .filter(|a| !keep.iter().any(|k| k.path == a.path))
            .cloned()
            .collect();
        if !fresh.iter().any(|p| p.kind != AttachmentKind::Folder) {
            // Only folders (paths) are new: no copy to wait for.
            let mut all = keep;
            if let Ok(mut r) = copy_all(&fresh, &[PathBuf::new()]) {
                all.extend(r.pop().unwrap_or_default());
            }
            self.edit_now(agent, item, text, Some(all), removed);
            return;
        }
        let dir = self.layout.agent(agent).attachments_of(item);
        let rx = spawn_copy(fresh, vec![dir]);
        self.composer.jobs.push(CopyJob {
            agent: agent.to_owned(),
            // The folder already exists for this item; it is not removed on a failed job.
            dirs: vec![],
            job: Job::Edit {
                item: item.to_owned(),
                text: text.to_owned(),
                keep,
                removed,
            },
            rx,
        });
    }

    fn edit_now(
        &mut self,
        agent: &str,
        item: &str,
        text: &str,
        attachments: Option<Vec<Attachment>>,
        removed: Vec<Attachment>,
    ) {
        let Some(rt) = self.rts.get_mut(agent) else {
            return;
        };
        match rt.queue.edit_with(item, text, attachments) {
            Ok(()) => {
                if item.starts_with("q-bot-") {
                    rt.bot_outcomes
                        .push((item.to_owned(), crate::BotOutcome::Cancelled));
                }
                for a in removed.iter().filter(|a| a.kind != AttachmentKind::Folder) {
                    let _ = fs::remove_file(&a.path); // harmless: a copy of ours; the original is untouched
                }
                self.qdirty.insert(agent.to_owned());
                self.log(EventKind::QueueEdit, Some(agent), json!({ "item": item }));
                self.emit(EngineEvent::Composer(ComposerEvent::Edited {
                    agent: agent.to_owned(),
                    item: item.to_owned(),
                }));
            }
            Err(e) => self.composer_refuse(agent, e.to_string(), false),
        }
    }

    // ---- copies --------------------------------------------------------------------------------

    /// Collect finished copy jobs (called every tick; never blocks).
    pub(crate) fn poll_copies(&mut self) {
        let mut i = 0;
        while i < self.composer.jobs.len() {
            let res = match self.composer.jobs[i].rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
                Err(TryRecvError::Disconnected) => Err("the copy was interrupted".into()),
            };
            let job = self.composer.jobs.remove(i);
            self.finish_job(job, res);
        }
    }

    fn finish_job(&mut self, job: CopyJob, res: CopyResult) {
        let agent = job.agent.clone();
        // A failed or interrupted copy leaves no folder behind (M6-R6).
        if res.is_err() {
            for d in &job.dirs {
                // harmless: a partial copy of ours; nothing else lives in it
                let _ = std::fs::remove_dir_all(d);
            }
        }
        match (job.job, res) {
            (
                Job::Add {
                    mut item,
                    steer,
                    top,
                    wake_note,
                },
                Ok(mut recs),
            ) => {
                item.attachments = recs.pop().unwrap_or_default();
                self.finish_add(&agent, *item, steer, top, wake_note);
            }
            (Job::Add { .. }, Err(why)) | (Job::Edit { .. }, Err(why)) => {
                self.fault(
                    "composer.copy",
                    Some(&agent),
                    format!("attachments could not be copied: {why}"),
                );
                self.emit(EngineEvent::Composer(ComposerEvent::CopyFailed {
                    agent,
                    reason: why,
                }));
            }
            (
                Job::Edit {
                    item,
                    text,
                    mut keep,
                    removed,
                },
                Ok(mut recs),
            ) => {
                keep.extend(recs.pop().unwrap_or_default());
                self.edit_now(&agent, &item, &text, Some(keep), removed);
            }
            (Job::Route(r), res) => self.finish_route_copies(*r, res),
            (Job::Chat(j), res) => self.finish_chat_copy(*j, res),
        }
    }

    /// Start copies for an agent's message: one folder per recipient. Returns false when the
    /// message was refused (the outbox file is already moved to `.failed`).
    pub(crate) fn start_route_copies(
        &mut self,
        route: crate::router::PendingRoute,
        refs: &[AttachmentRef],
    ) -> bool {
        let limits = self.settings.attachment_limits;
        let prepared = match prepare(refs, &limits) {
            Ok(p) => p,
            Err(why) => {
                self.route_fail(&route, &why);
                return false;
            }
        };
        let targets: Vec<PathBuf> = route
            .recipients
            .iter()
            .zip(&route.msg_ids)
            .map(|(r, id)| self.layout.agent(r).attachments_of(id))
            .collect();
        let sender = route.sender.clone();
        let rx = spawn_copy(prepared, targets.clone());
        self.composer.jobs.push(CopyJob {
            agent: sender,
            dirs: targets,
            job: Job::Route(Box::new(route)),
            rx,
        });
        true
    }

    /// Start the copy of a chat post's attachments into `chat\attachments\<post id>\`; the post
    /// is finished by `finish_chat_copy`. An `Err` means a limit refused it (nothing started).
    pub(crate) fn start_chat_copy(
        &mut self,
        refs: &[AttachmentRef],
        post: &str,
        job: crate::chat::ChatJob,
    ) -> Result<(), String> {
        let limits = self.settings.attachment_limits;
        let prepared = prepare(refs, &limits)?;
        let dir = self.layout.chat_attachments(post);
        let rx = spawn_copy(prepared, vec![dir.clone()]);
        self.composer.jobs.push(CopyJob {
            agent: String::new(),
            dirs: vec![dir],
            job: Job::Chat(Box::new(job)),
            rx,
        });
        Ok(())
    }

    // ---- deleting copies -----------------------------------------------------------------------

    /// Delete the copies of one queue item or message.
    pub(crate) fn delete_copies(&mut self, agent: &str, owner: &str) {
        let dir = self.layout.agent(agent).attachments_of(owner);
        if dir.exists() {
            let _ = fs::remove_dir_all(&dir); // harmless: folders of ours only; originals are elsewhere
        }
    }

    /// Delete copies of queue items that left the queue (the finished list keeps the newest 30).
    pub(crate) fn composer_sweep(&mut self, agent: &str) {
        let Some(rt) = self.rts.get(agent) else {
            return;
        };
        self.cancels
            .prune_retained(agent, |item| rt.queue.get(item).is_some());
        let root = self.layout.agent(agent).attachments();
        let Ok(rd) = fs::read_dir(&root) else {
            return;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with("q-") || !e.path().is_dir() {
                continue;
            }
            let known = rt.queue.get(&name).is_some_and(|i| {
                i.state != ItemState::Cancelled || self.cancels.is_retained(agent, &name)
            });
            if !known && !self.composer.owner_pending(agent, &name) {
                let _ = fs::remove_dir_all(e.path()); // harmless: trimmed or cancelled: the copies go too
            }
        }
    }

    // ---- Steer holds ---------------------------------------------------------------------------

    /// Why the waiting Steer of an agent is held back, if one waits.
    pub(crate) fn steer_hold(&self, agent: &str) -> Option<SteerHold> {
        let rt = self.rts.get(agent)?;
        rt.queue
            .items
            .iter()
            .find(|i| i.delivery == Delivery::Now && i.state == ItemState::Queued)?;
        let s = rt.session.as_ref()?;
        let rec = self.registry.get(agent)?;
        let provider = self.provider_for(&rec.provider);
        let screen = s.text();
        if provider.at_permission_prompt(&screen) || rt.question_waiting(&*provider, Some(&screen))
        {
            return Some(SteerHold::PermissionPrompt);
        }
        if s.since_user_input()
            .is_some_and(|d| d < self.cfg.typing_guard)
        {
            return Some(SteerHold::Typing);
        }
        None
    }

    /// Mark the queue dirty when the hold of a waiting Steer appears, changes or ends.
    pub(crate) fn composer_note_hold(&mut self, agent: &str) {
        let now = self.steer_hold(agent);
        let before = self.composer.holds.get(agent).copied();
        if now == before {
            return;
        }
        match now {
            Some(h) => {
                self.composer.holds.insert(agent.to_owned(), h);
            }
            None => {
                self.composer.holds.remove(agent);
            }
        }
        self.qdirty.insert(agent.to_owned());
    }

    // ---- who may Steer (M6-B05) ----------------------------------------------------------------

    /// Only the orchestrator's message may carry `delivery: now`; the app's own messages
    /// (breaker) are built with it directly and never come through here.
    pub(crate) fn may_steer(sender: &str) -> bool {
        sender == LEAD_ID
    }

    /// A message from an agent other than the orchestrator asked for `now`: it is delivered as a
    /// normal message and the app writes `steer-denied` (the sender gets no error).
    pub(crate) fn log_steer_denied(&mut self, sender: &str, to: &str, draft: &MessageDraft) {
        if sender != APP_SENDER {
            self.log(
                EventKind::SteerDenied,
                Some(sender),
                json!({ "from": sender, "to": to, "subject": draft.subject }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "am-composer-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn file(dir: &Path, name: &str, bytes: usize) -> String {
        let p = dir.join(name);
        fs::write(&p, vec![b'x'; bytes]).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn inspect_refuses_each_limit_with_its_reason() {
        let d = tmp("insp");
        let l = AttachmentLimits {
            max_count: 4,
            max_file_bytes: 100,
            max_message_bytes: 150,
        };
        let paths = vec![
            file(&d, "a.txt", 10),
            file(&d, "big.bin", 200),
            file(&d, "b.txt", 90),
            file(&d, "c.txt", 90),
            file(&d, "e.txt", 1),
        ];
        let r = inspect_attachments(&paths, &l);
        assert_eq!(r[0].refused, None);
        assert_eq!(r[1].refused.as_deref(), Some("over 100 B"));
        assert_eq!(r[2].refused, None);
        // 10 + 90 fit; the third file pushes the message over 150 bytes
        assert_eq!(r[3].refused.as_deref(), Some("message over 150 B"));
        // the fifth chip is past the count limit before anything else is looked at
        assert_eq!(r[4].refused.as_deref(), Some("more than 4 attachments"));
        let _ = &r;
        let m = inspect_attachments(&[d.join("nodir").to_string_lossy().into_owned()], &l);
        assert_eq!(m[0].refused.as_deref(), Some("folder not found"));
        let f = inspect_attachments(&[d.to_string_lossy().into_owned()], &l);
        assert_eq!(f[0].kind, AttachmentKind::Folder);
        assert_eq!(f[0].size, None);
    }

    #[test]
    fn copy_numbers_taken_names_and_leaves_originals() {
        let d = tmp("copy");
        let src = file(&d, "r.pdf", 5);
        let dest = d.join("out");
        let items = prepare(
            &[
                AttachmentRef::new(src.clone()),
                AttachmentRef::new(src.clone()),
            ],
            &AttachmentLimits::default(),
        )
        .unwrap();
        let r = copy_all(&items, std::slice::from_ref(&dest)).unwrap();
        assert_eq!(r[0][0].name, "r.pdf");
        assert_eq!(r[0][1].name, "2-r.pdf");
        assert!(Path::new(&src).exists(), "the original is untouched");
        assert_eq!(r[0][0].source.as_deref(), Some(src.as_str()));
        assert_eq!(r[0][0].kind, AttachmentKind::File);
    }

    #[test]
    fn a_folder_is_passed_as_a_path_and_nothing_is_copied() {
        let d = tmp("folder");
        let sub = d.join("proj");
        fs::create_dir_all(&sub).unwrap();
        let items = prepare(
            &[AttachmentRef::new(sub.to_string_lossy())],
            &AttachmentLimits::default(),
        )
        .unwrap();
        let dest = d.join("out");
        let r = copy_all(&items, std::slice::from_ref(&dest)).unwrap();
        assert_eq!(r[0][0].kind, AttachmentKind::Folder);
        assert_eq!(r[0][0].path, sub.to_string_lossy());
        assert!(!dest.exists());
    }

    #[test]
    fn a_failed_copy_leaves_no_partial_files() {
        let d = tmp("fail");
        let ok = file(&d, "a.txt", 3);
        let gone = d.join("b.txt");
        fs::write(&gone, "y").unwrap();
        let items = prepare(
            &[
                AttachmentRef::new(ok),
                AttachmentRef::new(gone.to_string_lossy()),
            ],
            &AttachmentLimits::default(),
        )
        .unwrap();
        fs::remove_file(&gone).unwrap(); // disappears between the check and the copy
        let dest = d.join("out");
        let e = copy_all(&items, std::slice::from_ref(&dest)).unwrap_err();
        assert!(e.contains("cannot copy"), "{e}");
        assert!(!dest.exists(), "the partial copy is removed");
    }

    #[test]
    fn a_pasted_draft_is_removed_after_copying_and_has_no_source() {
        let drafts = drafts_dir();
        fs::create_dir_all(&drafts).unwrap();
        let name = format!("pasted-test-{}.png", std::process::id());
        let src = file(&drafts, &name, 4);
        let d = tmp("draft");
        let items = prepare(
            &[AttachmentRef::new(src.clone())],
            &AttachmentLimits::default(),
        )
        .unwrap();
        let r = copy_all(&items, &[d.join("o")]).unwrap();
        assert_eq!(r[0][0].kind, AttachmentKind::Image);
        assert_eq!(r[0][0].source, None);
        assert!(!Path::new(&src).exists());
    }

    #[test]
    fn names_with_separators_are_cleaned() {
        let d = tmp("clean");
        let src = file(&d, "x.txt", 1);
        let mut r = AttachmentRef::new(src);
        r.name = Some("..\\..\\evil.txt".into());
        let items = prepare(&[r], &AttachmentLimits::default()).unwrap();
        assert_eq!(items[0].name, "evil.txt");
    }
}
