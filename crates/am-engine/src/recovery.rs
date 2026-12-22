//! Recovery after a crash or a kill (milestone 9, plan-m9.md 2.3).
//!
//! The floor files are the truth, so recovery is one pass over them when a floor opens, before
//! the first tick. It owns no state afterwards. It removes only what it can tie to the app: a
//! temp id found in `log.jsonl`, an owner id, the app's own temp file names, or an age over ten
//! minutes. Anything else is left and reported.
//!
//! Rules by number (the numbers of plan-m9.md 2.3):
//! 1 outbox file delivered but not filed: handled in `router.rs` (the message id comes from the
//!   outbox file, so a second delivery finds the first and only files it);
//! 2 queue items `delivering`: `prove_interrupted` looks for proof (a submit hook line after
//!   the queue was last saved, or the ack file) and records it; then `Queue::load` in `am-core`
//!   makes the proven ones `delivered`, requeues the rest (a Steer fails);
//! 3 temps half torn down, 4 attachment copies without an owner, 5 leftover temp files,
//!   8 files that do not parse: here;
//! 6 (clear cut off) needs no code: the Clear item stays first in `queue.json`;
//! 7 (CLI processes after the app died) is the Job Object of `am-term`;
//! 9 (floor lock) is an OS file lock that dies with the process;
//! 10 (mission run in flight): a mission that came due while the app was closed is `pending`
//!   at the next start (milestone 8), so no run is repeated silently.

use am_core::eventlog::{self, EventKind};
use am_core::fsutil;
use am_core::layout::FloorLayout;
use am_core::registry::Registry;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// A temp file or staging folder younger than this may belong to a write in progress.
pub const LEFTOVER_AGE: Duration = Duration::from_secs(600);

/// One thing the pass did.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryStep {
    /// The rule of plan-m9.md 2.3.
    pub rule: u8,
    pub what: String,
    pub path: Option<String>,
    pub agent: Option<String>,
}

/// What the pass did; shown once at the start as one line.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryReport {
    pub steps: Vec<RecoveryStep>,
}

impl RecoveryReport {
    fn push(
        &mut self,
        rule: u8,
        what: impl Into<String>,
        path: Option<&Path>,
        agent: Option<&str>,
    ) {
        self.steps.push(RecoveryStep {
            rule,
            what: what.into(),
            path: path.map(|p| p.display().to_string()),
            agent: agent.map(str::to_owned),
        });
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// "Recovered after the last close: 2 files kept as corrupt, 1 temp removed".
    pub fn summary(&self) -> String {
        let n = |rule: u8| self.steps.iter().filter(|s| s.rule == rule).count();
        let mut parts: Vec<String> = vec![];
        let mut add = |c: usize, one: &str, many: &str| {
            if c == 1 {
                parts.push(format!("1 {one}"));
            } else if c > 1 {
                parts.push(format!("{c} {many}"));
            }
        };
        add(n(8), "file kept as corrupt", "files kept as corrupt");
        add(n(3), "temp repaired", "temps repaired");
        add(n(4), "attachment copy removed", "attachment copies removed");
        add(n(5), "leftover file removed", "leftover files removed");
        add(n(2), "queued item recovered", "queued items recovered");
        add(n(11), "handoff recovered", "handoffs recovered");
        if parts.is_empty() {
            return String::new();
        }
        format!("Recovered after the last close: {}", parts.join(", "))
    }
}

fn old_enough(p: &Path) -> bool {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|d| d > LEFTOVER_AGE)
}

/// Whether the file parses as JSON (an empty or unreadable file is not "corrupt": the loader
/// has its own answer for those).
fn parses(p: &Path) -> bool {
    match fs::read_to_string(p) {
        Ok(t) => t.trim().is_empty() || serde_json::from_str::<Value>(&t).is_ok(),
        Err(_) => true,
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Step 8: a floor file that does not parse is kept as `<name>.corrupt-<time>` so the loader
/// starts from a default instead of failing. Runs before any file is loaded.
pub fn quarantine_corrupt(layout: &FloorLayout) -> RecoveryReport {
    let mut r = RecoveryReport::default();
    let mut files: Vec<(PathBuf, Option<String>)> = vec![
        (layout.settings(), None),
        (layout.registry(), None),
        (layout.usage(), None),
        (layout.chat_prompt_history(), None),
        (layout.handoff_journal(), None),
    ];
    if let Ok(rd) = fs::read_dir(layout.agents()) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                let id = e.file_name().to_string_lossy().into_owned();
                files.push((layout.agent(&id).prompt_history(), Some(id.clone())));
                files.push((layout.agent(&id).queue(), Some(id)));
            }
        }
    }
    for (p, agent) in files {
        if p.is_file() && !parses(&p) {
            if let Some(to) = fsutil::quarantine(&p) {
                r.push(
                    8,
                    format!(
                        "{} did not parse; kept as {}",
                        file_name(&p),
                        file_name(&to)
                    ),
                    Some(&to),
                    agent.as_deref(),
                );
            }
        }
    }
    r
}

/// The machine-wide files (`app.json`, `limits.json`) get the same rule before the engine loads
/// them. Returns where the bad file went.
pub fn quarantine_corrupt_file(path: &Path) -> Option<PathBuf> {
    if path.is_file() && !parses(path) {
        return fsutil::quarantine(path);
    }
    None
}

fn is_ours(name: &str) -> bool {
    name.contains(".am-tmp-")
        || (name.starts_with('.') && name.ends_with(".tmp"))
        || name.starts_with(".installing-")
        || name.starts_with(".old-")
}

fn walk_leftovers(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        // `.git`, worktrees and the user's own project are never entered.
        if name == ".git" || name == "worktrees" {
            continue;
        }
        if is_ours(&name) {
            out.push(p);
        } else if p.is_dir() {
            walk_leftovers(&p, depth + 1, out);
        }
    }
}

/// Step 5: temp files of atomic writes and skill staging folders, when older than ten minutes.
pub fn sweep_leftovers(layout: &FloorLayout) -> RecoveryReport {
    let mut r = RecoveryReport::default();
    let mut found = vec![];
    walk_leftovers(&layout.floor(), 0, &mut found);
    for p in found {
        if !old_enough(&p) {
            continue;
        }
        let gone = if p.is_dir() {
            fs::remove_dir_all(&p).is_ok()
        } else {
            fs::remove_file(&p).is_ok()
        };
        if gone {
            r.push(
                5,
                format!("removed leftover {}", file_name(&p)),
                Some(&p),
                None,
            );
        }
    }
    r
}

/// Ids of temps the log says were started (step 3 removes only what it can tie to the log).
fn logged_temp_ids(layout: &FloorLayout) -> HashSet<String> {
    eventlog::read_all(layout)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.kind == EventKind::TempStart)
        .filter_map(|e| e.agent)
        .collect()
}

/// Step 3: a temp that was torn down halfway. A registry entry of a temp whose folder is gone is
/// removed; the folder of a temp the log knows but the registry does not is removed.
pub fn repair_temps(layout: &FloorLayout, registry: &mut Registry) -> RecoveryReport {
    let mut r = RecoveryReport::default();
    let missing: Vec<String> = registry
        .agents
        .iter()
        .filter(|a| a.is_temp && !layout.agent(&a.id).dir().is_dir())
        .map(|a| a.id.clone())
        .collect();
    for id in missing {
        if registry.remove(layout, &id).is_ok() {
            r.push(
                3,
                format!("temp {id} had no folder; its entry was removed"),
                None,
                Some(&id),
            );
        }
    }
    let known: HashSet<String> = registry.agents.iter().map(|a| a.id.clone()).collect();
    let temps = logged_temp_ids(layout);
    if let Ok(rd) = fs::read_dir(layout.agents()) {
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir()
                && !known.contains(&id)
                && temps.contains(&id)
                && fs::remove_dir_all(e.path()).is_ok()
            {
                r.push(
                    3,
                    format!("temp {id} had no registry entry; its folder was removed"),
                    Some(&e.path()),
                    Some(&id),
                );
            }
        }
    }
    if let Ok(rd) = fs::read_dir(layout.worktrees()) {
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() && !known.contains(&id) && temps.contains(&id) {
                // Removing a worktree is git's job; a plain delete would leave git's record.
                r.push(
                    3,
                    format!(
                        "worktree of temp {id} is left over: remove it with `git worktree remove`"
                    ),
                    Some(&e.path()),
                    Some(&id),
                );
            }
        }
    }
    r
}

/// Step 4: attachment copies whose owner no longer exists. A `q-*` folder needs its queue item;
/// a message-id folder needs the message in an inbox folder or a sender's outbox.
pub fn sweep_orphan_copies(layout: &FloorLayout, registry: &Registry) -> RecoveryReport {
    let mut r = RecoveryReport::default();
    for rec in &registry.agents {
        let a = layout.agent(&rec.id);
        let Ok(rd) = fs::read_dir(a.attachments()) else {
            continue;
        };
        let queue = am_core::queue::Queue::load(layout, &rec.id).unwrap_or_default();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !e.path().is_dir() {
                continue;
            }
            let has_owner = if name.starts_with("q-") {
                queue.get(&name).is_some()
            } else {
                let file = format!("{name}.json");
                [a.inbox(), a.inbox_done(), a.inbox_cancelled()]
                    .iter()
                    .any(|d| d.join(&file).is_file())
                    || registry.agents.iter().any(|o| {
                        let oa = layout.agent(&o.id);
                        oa.outbox_sent().join(&file).is_file() || oa.outbox().join(&file).is_file()
                    })
            };
            // A very young folder may be a copy in progress.
            if !has_owner && old_enough(&e.path()) && fs::remove_dir_all(e.path()).is_ok() {
                r.push(
                    4,
                    format!("removed attachment copy {name} (no owner)"),
                    Some(&e.path()),
                    Some(&rec.id),
                );
            }
        }
    }
    r
}

/// Rule 2, proof: for each `delivering` item look for what shows the prompt was submitted before
/// the app stopped: a `UserPromptSubmit` hook line written after `queue.json` was last saved
/// (the file is saved when an item becomes `delivering`, so a later submit line is its), or the
/// brief's one-time code in the ack file. Found: the item gets `proof` and `Queue::load` makes
/// it `delivered`, so the prompt is never typed twice. Must run before `count_interrupted`
/// and before any queue is loaded.
pub fn prove_interrupted(layout: &FloorLayout, registry: &Registry) -> RecoveryReport {
    use am_core::queue::{ItemState, Queue};
    let mut r = RecoveryReport::default();
    for rec in &registry.agents {
        let al = layout.agent(&rec.id);
        let qp = al.queue();
        let Ok(mut q) = Queue::load_raw(layout, &rec.id) else {
            continue; // an unreadable file is the business of the corrupt-file rule
        };
        if !q.items.iter().any(|i| i.state == ItemState::Delivering) {
            continue;
        }
        let saved = fs::metadata(&qp).and_then(|m| m.modified()).ok();
        let submits = saved
            .map(|s| submits_after(&al.telemetry_events(), s))
            .unwrap_or(0);
        let ack = fs::read_to_string(al.ack()).unwrap_or_default();
        let mut hook_left = submits;
        let mut changed = false;
        for it in q
            .items
            .iter_mut()
            .filter(|i| i.state == ItemState::Delivering && i.proof.is_none())
        {
            let proof = if it.code.as_deref().is_some_and(|c| ack.contains(c)) {
                Some("ack")
            } else if hook_left > 0 {
                hook_left -= 1;
                Some("hook")
            } else {
                None
            };
            if let Some(p) = proof {
                it.proof = Some(p.to_owned());
                changed = true;
                r.push(
                    2,
                    format!(
                        "an item being typed has proof ({p}) and is delivered, not typed again"
                    ),
                    Some(&qp),
                    Some(&rec.id),
                );
            }
        }
        if changed {
            if let Err(e) = q.save(layout, &rec.id) {
                tracing::warn!(agent = %rec.id, "cannot save the queue with proof: {e}");
            }
        }
    }
    r
}

/// Count `UserPromptSubmit` lines of the telemetry file stamped after `since`.
fn submits_after(path: &Path, since: SystemTime) -> usize {
    let since: chrono::DateTime<chrono::Utc> = since.into();
    let since = since.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let Ok(text) = fs::read_to_string(path) else {
        return 0;
    };
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v.get("ev").and_then(Value::as_str) == Some("UserPromptSubmit"))
        .filter_map(|v| v.get("t").and_then(Value::as_str).map(str::to_owned))
        .filter(|t| am_core::activity::ms_between(&since, t).is_some_and(|ms| ms > 0))
        .count()
}

/// Rule 2 is finished by `Queue::load`; this counts the items it will change so the report says so.
pub fn count_interrupted(layout: &FloorLayout, registry: &Registry) -> RecoveryReport {
    let mut r = RecoveryReport::default();
    for rec in &registry.agents {
        let p = layout.agent(&rec.id).queue();
        let Ok(t) = fs::read_to_string(&p) else {
            continue;
        };
        let n = serde_json::from_str::<Value>(&t)
            .ok()
            .and_then(|v| v.get("items").cloned())
            .and_then(|i| i.as_array().cloned())
            .map(|a| {
                a.iter()
                    .filter(|i| {
                        i.get("state").and_then(Value::as_str) == Some("delivering")
                            && i.get("proof").is_none_or(Value::is_null)
                    })
                    .count()
            })
            .unwrap_or(0);
        for _ in 0..n {
            r.push(
                2,
                "an item that was being typed is queued again (or failed, for a Steer)",
                Some(&p),
                Some(&rec.id),
            );
        }
    }
    r
}

/// Step 11 (M23d): finish or roll back an interrupted worker/temp handoff journal after
/// `Registry::load` and before `sweep_orphan_copies` and `start_all`.
pub fn recover_handoff(layout: &FloorLayout, registry: &mut Registry) -> RecoveryReport {
    use am_core::handoff::{HandoffJournal, JournalStage};
    let mut r = RecoveryReport::default();
    let jp = layout.handoff_journal();
    let mut journal = match HandoffJournal::load(layout) {
        Ok(Some(j)) => j,
        Ok(None) => return r,
        Err(e) => {
            tracing::warn!(code = "recovery.step", "cannot read handoff journal: {e}");
            return r;
        }
    };
    match journal.stage {
        JournalStage::Stopping => {
            if let Err(e) = HandoffJournal::remove(layout) {
                tracing::warn!(
                    code = "recovery.step",
                    "cannot remove unstarted handoff journal: {e}"
                );
            } else {
                r.push(
                    11,
                    format!(
                        "discarded unstarted handoff journal from {} to {}",
                        journal.source, journal.target
                    ),
                    Some(&jp),
                    Some(&journal.source),
                );
            }
        }
        JournalStage::MovingFiles
        | JournalStage::ReassigningBoard
        | JournalStage::StartingTarget => {
            if let Err(e) = crate::handoff::recover_worker_journal(layout, registry, &mut journal) {
                tracing::warn!(
                    code = "recovery.step",
                    "cannot recover handoff journal from {} to {}: {e}",
                    journal.source,
                    journal.target
                );
            } else {
                r.push(
                    11,
                    format!(
                        "completed interrupted handoff from {} to {}",
                        journal.source, journal.target
                    ),
                    Some(&jp),
                    Some(&journal.target),
                );
            }
        }
    }
    r
}

/// Write one `recovery` log line per step.
pub fn log_steps(layout: &FloorLayout, report: &RecoveryReport) {
    for s in &report.steps {
        let ev = eventlog::LogEvent::new(
            EventKind::Recovery,
            s.agent.as_deref(),
            json!({ "rule": s.rule, "what": s.what, "path": s.path }),
        );
        if let Err(e) = eventlog::append(layout, &ev) {
            tracing::warn!(
                code = "recovery.step",
                "cannot write a recovery log line: {e}"
            );
        }
    }
}
