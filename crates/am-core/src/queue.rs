//! The per-agent prompt queue (milestone 2, plan.md section 3.6). Pure data and rules; the engine
//! decides *when* an item is typed. Stored in `agents\<id>\queue.json`, written by the app only.

use crate::attachment::Attachment;
use crate::error::{Error, Result};
use crate::fsutil::{atomic_write_json, read_json};
use crate::layout::FloorLayout;
use serde::{Deserialize, Serialize};

/// Most items that may wait in one queue (queued, being delivered or failed).
pub const QUEUE_CAP: usize = 100;
/// Finished items (delivered or cancelled) kept for display.
pub const FINISHED_KEEP: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueSource {
    User,
    Agent,
    App,
    Automation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueKind {
    /// Text typed as written (user prompt, app prompt, automation).
    Prompt,
    /// A wake that prints inbox messages (`message_ids`).
    Messages,
    /// Reset the context.
    Clear,
    /// Start brief (or a temp's objective); `text` holds it.
    Brief,
    /// One update of a Realtime meeting for its assistant (milestone 11); `text` holds it. Typed
    /// like a prompt, shown as "meeting update".
    Meeting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemState {
    Queued,
    Delivering,
    Delivered,
    Failed,
    Cancelled,
}

impl ItemState {
    /// Counts against the cap and still has work to do or needs the user.
    pub fn is_open(self) -> bool {
        matches!(
            self,
            ItemState::Queued | ItemState::Delivering | ItemState::Failed
        )
    }
}

/// When an item may be typed (milestone 5, plan 3.9 "forced delivery").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Delivery {
    /// Only when the agent is idle (every item written before milestone 5).
    #[default]
    Idle,
    /// At once, also inside a running turn; goes ahead of every queued item.
    Now,
}

impl Delivery {
    fn is_idle(&self) -> bool {
        *self == Delivery::Idle
    }
}

/// Why a queue types nothing (plan 3.9 "one pause record"). Declared in order of strength: the
/// row shows the smallest (strongest) one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PauseKind {
    BreakerStop,
    Limit,
    Budget,
    DeliveryFailed,
    Constrain,
    User,
    Cancelled,
}

impl PauseKind {
    pub fn name(self) -> &'static str {
        match self {
            PauseKind::BreakerStop => "breaker-stop",
            PauseKind::Limit => "limit",
            PauseKind::Budget => "budget",
            PauseKind::DeliveryFailed => "delivery-failed",
            PauseKind::Constrain => "constrain",
            PauseKind::User => "user",
            PauseKind::Cancelled => "cancelled",
        }
    }
}

/// One entry of `pauseReasons[]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PauseReason {
    pub reason: PauseKind,
    pub since: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// For `budget` and `limit`: when the reason is expected to clear (ISO time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
}

/// Label of a prompt that a chat bot submitted (M28). It is only a label for the queue view:
/// never proof for authorization or answer routing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotOrigin {
    /// `telegram`, `discord` or `slack`.
    pub platform: String,
    pub sender_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: String,
    pub source: QueueSource,
    pub kind: QueueKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub message_ids: Vec<String>,
    pub state: ItemState,
    pub added_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_at: Option<String>,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// One-time code a `Brief` carries; proof of receipt is the agent echoing it (plan 3.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// How delivery was proven (`hook`, `screen`, `ack`); set when the item is delivered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
    /// `idle` (default) or `now`. Old files have no field and load as `idle`.
    #[serde(default, skip_serializing_if = "Delivery::is_idle")]
    pub delivery: Delivery,
    /// Files, images and folders sent with the text (milestone 6); old files have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// True when re-queued once after an unrequested interrupted turn (M23a L1, AMN-67).
    #[serde(default, skip_serializing_if = "is_false")]
    pub interrupt_retried: bool,
    /// Optional PRD target for PRD Development Mode prompt injection (M25).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prd_id: Option<String>,
    /// Set only by the bot submission path (M28); the source stays `User`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_origin: Option<BotOrigin>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveTo {
    Up,
    Down,
    Top,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Queue {
    /// Every reason the queue types nothing; each is added and removed on its own.
    #[serde(default, rename = "pauseReasons")]
    pub pause_reasons: Vec<PauseReason>,
    /// Read only: `paused` of a pre-milestone-5 file. Moved into `pause_reasons` by `load`.
    #[serde(default, rename = "paused", skip_serializing)]
    legacy_paused: bool,
    /// Read only: `pause_reason` of a pre-milestone-5 file.
    #[serde(default, rename = "pause_reason", skip_serializing)]
    legacy_pause_reason: Option<String>,
    /// Array order is delivery order. Finished items sit after the open ones.
    #[serde(default)]
    pub items: Vec<QueueItem>,
}

fn new_item_id() -> String {
    format!("q-{}", &uuid::Uuid::new_v4().simple().to_string()[..10])
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

impl QueueItem {
    pub fn new(source: QueueSource, kind: QueueKind) -> Self {
        Self {
            id: new_item_id(),
            source,
            kind,
            text: None,
            message_ids: vec![],
            state: ItemState::Queued,
            added_at: now(),
            delivered_at: None,
            attempts: 0,
            error: None,
            code: None,
            proof: None,
            delivery: Delivery::Idle,
            attachments: vec![],
            interrupt_retried: false,
            prd_id: None,
            bot_origin: None,
        }
    }
    /// The app's own message that is typed at once (breaker steer and constrain).
    pub fn now_prompt(source: QueueSource, text: impl Into<String>) -> Self {
        let mut i = Self::prompt(source, text);
        i.delivery = Delivery::Now;
        i
    }
    pub fn prompt(source: QueueSource, text: impl Into<String>) -> Self {
        let mut i = Self::new(source, QueueKind::Prompt);
        i.text = Some(text.into());
        i
    }
    pub fn messages(source: QueueSource, ids: Vec<String>) -> Self {
        let mut i = Self::new(source, QueueKind::Messages);
        i.message_ids = ids;
        i
    }
    pub fn brief(text: impl Into<String>, code: Option<String>) -> Self {
        let mut i = Self::new(QueueSource::App, QueueKind::Brief);
        i.text = Some(text.into());
        i.code = code;
        i
    }
    pub fn clear() -> Self {
        Self::new(QueueSource::App, QueueKind::Clear)
    }
    /// One update of a Realtime meeting for its assistant (milestone 11): source `app`, kind
    /// `meeting`, `text` is the update.
    pub fn meeting(text: impl Into<String>) -> Self {
        let mut i = Self::new(QueueSource::App, QueueKind::Meeting);
        i.text = Some(text.into());
        i
    }
    /// One line for lists.
    pub fn preview(&self, max_chars: usize) -> String {
        let raw = match self.kind {
            QueueKind::Prompt | QueueKind::Brief => self.text.clone().unwrap_or_default(),
            QueueKind::Messages => format!("{} message(s)", self.message_ids.len()),
            QueueKind::Clear => "clear context".to_owned(),
            QueueKind::Meeting => "meeting update".to_owned(),
        };
        let one: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if one.chars().count() <= max_chars {
            one
        } else {
            let mut s: String = one.chars().take(max_chars.saturating_sub(1)).collect();
            s.push('…');
            s
        }
    }
}

impl Queue {
    /// The file as written, with no recovery rule applied (`delivering` stays `delivering`).
    /// The recovery pass uses it to look for proof before `load` decides.
    pub fn load_raw(layout: &FloorLayout, agent: &str) -> Result<Self> {
        let p = layout.agent(agent).queue();
        if !p.exists() {
            return Ok(Self::default());
        }
        let mut q: Queue = read_json(&p)?;
        q.migrate_legacy_pause();
        Ok(q)
    }

    pub fn load(layout: &FloorLayout, agent: &str) -> Result<Self> {
        let mut q = Self::load_raw(layout, agent)?;
        // An item that was being typed when the app stopped (H3b): with proof it was delivered;
        // a Steer (`delivery: now`) is not typed again, it failed with "app closed"; any other
        // unproven item goes back in the line.
        for it in &mut q.items {
            if it.state != ItemState::Delivering {
                continue;
            }
            if it.proof.is_some() {
                it.state = ItemState::Delivered;
            } else if it.delivery == Delivery::Now {
                it.state = ItemState::Failed;
                it.error = Some("app closed".into());
            } else {
                it.state = ItemState::Queued;
            }
        }
        Ok(q)
    }

    pub fn save(&self, layout: &FloorLayout, agent: &str) -> Result<()> {
        atomic_write_json(&layout.agent(agent).queue(), self)
    }

    pub fn open_count(&self) -> usize {
        self.items.iter().filter(|i| i.state.is_open()).count()
    }
    pub fn queued_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.state == ItemState::Queued)
            .count()
    }
    pub fn failed_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.state == ItemState::Failed)
            .count()
    }
    pub fn get(&self, id: &str) -> Option<&QueueItem> {
        self.items.iter().find(|i| i.id == id)
    }
    fn get_mut(&mut self, id: &str) -> Result<&mut QueueItem> {
        self.items
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or_else(|| Error::NotFound(format!("queue item {id}")))
    }

    /// Add at the end of the open items (before the finished history). Refused past the cap.
    pub fn add(&mut self, item: QueueItem) -> Result<String> {
        if self.open_count() >= QUEUE_CAP {
            return Err(Error::Invalid(format!(
                "queue is full ({QUEUE_CAP} items); cancel something first"
            )));
        }
        let id = item.id.clone();
        let at = self.first_finished_index();
        self.items.insert(at, item);
        Ok(id)
    }

    /// Put an item first (a clear or a brief goes ahead of everything).
    pub fn add_front(&mut self, item: QueueItem) -> Result<String> {
        if self.open_count() >= QUEUE_CAP {
            return Err(Error::Invalid(format!(
                "queue is full ({QUEUE_CAP} items); cancel something first"
            )));
        }
        let id = item.id.clone();
        self.items.insert(0, item);
        Ok(id)
    }

    /// Add an item of the app's own clear flow (summary prompt, clear): the cap does not apply,
    /// else a full queue would skip the summary or the reset. `front` puts it ahead of every
    /// open item, else at the end of the open items.
    pub fn add_forced(&mut self, item: QueueItem, front: bool) -> String {
        let id = item.id.clone();
        let at = if front {
            0
        } else {
            self.first_finished_index()
        };
        self.items.insert(at, item);
        id
    }

    fn first_finished_index(&self) -> usize {
        self.items
            .iter()
            .position(|i| !i.state.is_open())
            .unwrap_or(self.items.len())
    }

    /// The last item when it is a waiting `Messages` item: the next message joins it.
    pub fn trailing_messages_item(&mut self) -> Option<&mut QueueItem> {
        let end = self.first_finished_index();
        self.items[..end].last_mut().filter(|i| {
            i.kind == QueueKind::Messages
                && i.state == ItemState::Queued
                && i.delivery == Delivery::Idle
        })
    }

    /// The next item to type, or `None` (empty, paused, or a failed item blocks the queue).
    pub fn next_deliverable(&self) -> Option<&QueueItem> {
        self.next_deliverable_with(false, |_| true)
    }

    /// Like [`Queue::next_deliverable`]. While `constrain` is the only pause reason, only items
    /// `allow` accepts are typed; the others stay held.
    pub fn next_deliverable_where(&self, allow: impl Fn(&QueueItem) -> bool) -> Option<&QueueItem> {
        self.next_deliverable_with(false, allow)
    }

    /// Like [`Queue::next_deliverable_where`], optionally skipping `Failed` items when M16
    /// non-blocking failed-queue mode (`skip_failed = true`) is enabled.
    pub fn next_deliverable_with(
        &self,
        skip_failed: bool,
        allow: impl Fn(&QueueItem) -> bool,
    ) -> Option<&QueueItem> {
        if self.blocks_all() {
            return None;
        }
        let constrained = self.has_pause(PauseKind::Constrain);
        // Nothing is typed while one item is being delivered (one item per turn).
        if self.items.iter().any(|i| i.state == ItemState::Delivering) {
            return None;
        }
        // A forced item goes ahead of everything that waits for idle.
        if let Some(now) = self
            .items
            .iter()
            .find(|i| i.delivery == Delivery::Now && i.state == ItemState::Queued)
        {
            return Some(now);
        }
        for i in self.items.iter().filter(|i| i.state.is_open()) {
            match i.state {
                ItemState::Failed => {
                    if skip_failed {
                        continue;
                    }
                    return None; // a failed item: the user must retry or cancel it
                }
                ItemState::Queued => {
                    if !constrained || allow(i) {
                        return Some(i);
                    }
                }
                _ => return None,
            }
        }
        None
    }

    /// Edit the text of the user's own queued prompt.
    pub fn edit(&mut self, id: &str, text: &str) -> Result<()> {
        self.edit_with(id, text, None)
    }

    /// Edit text and, when `attachments` is given, the attachment list. A text may be empty
    /// when attachments remain. A Steer (`now`) cannot be edited: it is typed or it fails.
    pub fn edit_with(
        &mut self,
        id: &str,
        text: &str,
        attachments: Option<Vec<Attachment>>,
    ) -> Result<()> {
        let it = self.get_mut(id)?;
        if it.delivery == Delivery::Now {
            return Err(Error::Invalid("a Steer cannot be edited".into()));
        }
        if it.state != ItemState::Queued {
            return Err(Error::Invalid("only a queued item can be edited".into()));
        }
        if it.source != QueueSource::User || it.kind != QueueKind::Prompt {
            return Err(Error::Invalid(
                "only prompts the user wrote can be edited".into(),
            ));
        }
        let remaining = attachments.as_ref().map_or(it.attachments.len(), Vec::len);
        if text.trim().is_empty() && remaining == 0 {
            return Err(Error::Invalid("the prompt is empty".into()));
        }
        it.text = Some(text.to_owned());
        if let Some(a) = attachments {
            it.attachments = a;
        }
        Ok(())
    }

    /// Cancel a queued or failed item. Returns the item (so the engine can file its messages).
    pub fn cancel(&mut self, id: &str) -> Result<QueueItem> {
        let it = self.get_mut(id)?;
        match it.state {
            ItemState::Queued | ItemState::Failed => {}
            ItemState::Delivering => {
                return Err(Error::Invalid(
                    "the item is being delivered and can no longer be changed".into(),
                ))
            }
            _ => return Err(Error::Invalid("the item is already finished".into())),
        }
        it.state = ItemState::Cancelled;
        let done = it.clone();
        self.settle(id);
        self.trim_finished();
        Ok(done)
    }

    /// Move a queued item. Only queued items move, and only among queued items.
    pub fn move_item(&mut self, id: &str, to: MoveTo) -> Result<()> {
        let pos = self
            .items
            .iter()
            .position(|i| i.id == id)
            .ok_or_else(|| Error::NotFound(format!("queue item {id}")))?;
        if self.items[pos].state != ItemState::Queued {
            return Err(Error::Invalid("only a queued item can be moved".into()));
        }
        // A move never passes an item that is not queued (delivering or failed): it stays within
        // the run of queued items that contains `pos` (M2-R4).
        let queued = |i: usize| self.items[i].state == ItemState::Queued;
        let mut first = pos;
        while first > 0 && queued(first - 1) {
            first -= 1;
        }
        let mut last = pos;
        while last + 1 < self.items.len() && queued(last + 1) {
            last += 1;
        }
        let new = match to {
            MoveTo::Up => pos.saturating_sub(1).max(first),
            MoveTo::Down => (pos + 1).min(last),
            MoveTo::Top => first,
        };
        if new != pos {
            let it = self.items.remove(pos);
            self.items.insert(new, it);
        }
        Ok(())
    }

    // ---- pause reasons (plan 3.9) ----

    fn migrate_legacy_pause(&mut self) {
        if self.legacy_paused && self.pause_reasons.is_empty() {
            match self.legacy_pause_reason.take() {
                Some(why) => self.add_pause(PauseKind::DeliveryFailed, Some(why), None),
                None => self.add_pause(PauseKind::User, None, None),
            }
        }
        self.legacy_paused = false;
        self.legacy_pause_reason = None;
    }

    /// Add a reason, or update it when the queue already has it (one entry per reason).
    pub fn add_pause(&mut self, reason: PauseKind, detail: Option<String>, until: Option<String>) {
        if let Some(e) = self.pause_reasons.iter_mut().find(|e| e.reason == reason) {
            e.detail = detail;
            e.until = until;
            return;
        }
        self.pause_reasons.push(PauseReason {
            reason,
            since: now(),
            detail,
            until,
        });
    }
    /// Remove one reason; the others stay. Returns whether it was there.
    pub fn remove_pause(&mut self, reason: PauseKind) -> bool {
        let n = self.pause_reasons.len();
        self.pause_reasons.retain(|e| e.reason != reason);
        self.pause_reasons.len() != n
    }
    pub fn has_pause(&self, reason: PauseKind) -> bool {
        self.pause_reasons.iter().any(|e| e.reason == reason)
    }
    pub fn pause_entry(&self, reason: PauseKind) -> Option<&PauseReason> {
        self.pause_reasons.iter().find(|e| e.reason == reason)
    }
    /// Any reason at all (the row shows a pause chip, `constrain` included).
    pub fn is_paused(&self) -> bool {
        !self.pause_reasons.is_empty()
    }
    /// A reason other than `constrain`: nothing is typed automatically.
    pub fn blocks_all(&self) -> bool {
        self.pause_reasons
            .iter()
            .any(|e| e.reason != PauseKind::Constrain)
    }
    /// A reason other than `constrain` and `cancelled`: Steer is refused.
    pub fn blocks_steer(&self) -> bool {
        self.pause_reasons
            .iter()
            .any(|e| !matches!(e.reason, PauseKind::Constrain | PauseKind::Cancelled))
    }
    /// The strongest reason (the chip), if any.
    pub fn strongest_pause(&self) -> Option<PauseKind> {
        self.pause_reasons.iter().map(|e| e.reason).min()
    }

    /// Pause by the user (`None`) or after a failed delivery (`Some(reason)`).
    pub fn pause(&mut self, reason: Option<String>) {
        match reason {
            None => self.add_pause(PauseKind::User, None, None),
            Some(r) => self.add_pause(PauseKind::DeliveryFailed, Some(r), None),
        }
    }
    /// The user's resume: removes the user, failed-delivery and cancelled pauses, nothing else.
    pub fn resume(&mut self) {
        self.remove_pause(PauseKind::User);
        self.remove_pause(PauseKind::DeliveryFailed);
        self.remove_pause(PauseKind::Cancelled);
    }
    /// Text of the failed-delivery pause (the old `pause_reason` field of the view).
    pub fn failure_reason(&self) -> Option<String> {
        self.pause_entry(PauseKind::DeliveryFailed)
            .and_then(|e| e.detail.clone())
    }

    pub fn mark_delivering(&mut self, id: &str) -> Result<()> {
        let it = self.get_mut(id)?;
        it.state = ItemState::Delivering;
        it.attempts += 1;
        it.error = None;
        Ok(())
    }
    pub fn mark_delivered(&mut self, id: &str) -> Result<QueueItem> {
        let it = self.get_mut(id)?;
        it.state = ItemState::Delivered;
        it.delivered_at = Some(now());
        it.error = None;
        let done = it.clone();
        self.settle(id);
        self.trim_finished();
        Ok(done)
    }
    pub fn mark_failed(&mut self, id: &str, reason: &str) -> Result<()> {
        let pos = self
            .items
            .iter()
            .position(|i| i.id == id)
            .ok_or_else(|| Error::NotFound(format!("queue item {id}")))?;
        let was_finished = !self.items[pos].state.is_open();
        self.items[pos].state = ItemState::Failed;
        self.items[pos].error = Some(reason.to_owned());
        if was_finished {
            let it = self.items.remove(pos);
            let at = self.first_finished_index();
            self.items.insert(at, it);
        }
        Ok(())
    }
    /// Mark a `Delivering` or `Delivered` turn item as cancelled (M23a `CancelTurn`).
    pub fn mark_cancelled(&mut self, id: &str) -> Result<QueueItem> {
        let it = self.get_mut(id)?;
        if !matches!(it.state, ItemState::Delivering | ItemState::Delivered) {
            return Err(Error::Invalid(
                "only a delivering or delivered item can be marked cancelled".into(),
            ));
        }
        it.state = ItemState::Cancelled;
        let done = it.clone();
        self.settle(id);
        self.trim_finished();
        Ok(done)
    }
    /// A failed item goes back to the head of the line for another try.
    pub fn retry(&mut self, id: &str) -> Result<()> {
        let it = self.get_mut(id)?;
        if it.state != ItemState::Failed {
            return Err(Error::Invalid("only a failed item can be retried".into()));
        }
        it.state = ItemState::Queued;
        it.error = None;
        Ok(())
    }
    /// Drop every open item (a temp's queue at teardown). Returns them.
    pub fn drain_open(&mut self) -> Vec<QueueItem> {
        let (open, rest): (Vec<_>, Vec<_>) = self.items.drain(..).partition(|i| i.state.is_open());
        self.items = rest;
        open
    }

    /// Move a just-finished item behind the open items.
    fn settle(&mut self, id: &str) {
        if let Some(pos) = self.items.iter().position(|i| i.id == id) {
            let it = self.items.remove(pos);
            self.items.push(it);
        }
    }
    fn trim_finished(&mut self) {
        let finished = self.items.iter().filter(|i| !i.state.is_open()).count();
        if finished > FINISHED_KEEP {
            let mut drop = finished - FINISHED_KEEP;
            self.items.retain(|i| {
                if !i.state.is_open() && drop > 0 {
                    drop -= 1;
                    false
                } else {
                    true
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;

    fn p(t: &str) -> QueueItem {
        QueueItem::prompt(QueueSource::User, t)
    }

    #[test]
    fn old_queue_file_loads_without_bot_origin_and_label_round_trips() {
        let old = r#"{"items":[{"id":"q-1","source":"user","kind":"prompt","text":"hi","state":"queued","added_at":"2026-01-01T00:00:00.000Z"}]}"#;
        let queue: Queue = serde_json::from_str(old).unwrap();
        assert!(queue.items[0].bot_origin.is_none());
        let text = serde_json::to_string(&queue).unwrap();
        assert!(!text.contains("bot_origin"), "absent label is not written");
        let mut labelled = p("x");
        labelled.bot_origin = Some(BotOrigin {
            platform: "telegram".into(),
            sender_id: "42".into(),
        });
        let back: QueueItem =
            serde_json::from_str(&serde_json::to_string(&labelled).unwrap()).unwrap();
        assert_eq!(back.bot_origin, labelled.bot_origin);
        assert_eq!(back.source, QueueSource::User);
    }

    #[test]
    fn fifo_order_and_next_deliverable() {
        let mut q = Queue::default();
        let a = q.add(p("a")).unwrap();
        let b = q.add(p("b")).unwrap();
        assert_eq!(q.next_deliverable().unwrap().id, a);
        q.mark_delivering(&a).unwrap();
        assert!(q.next_deliverable().is_none(), "one item per turn");
        q.mark_delivered(&a).unwrap();
        assert_eq!(q.next_deliverable().unwrap().id, b);
        // delivered history sits behind the open items
        let c = q.add(p("c")).unwrap();
        let ids: Vec<&str> = q.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, [&b, &c, &a]);
    }

    #[test]
    fn edit_only_users_own_queued_prompts() {
        let mut q = Queue::default();
        let u = q.add(p("hello")).unwrap();
        let ag = q
            .add(QueueItem::messages(QueueSource::Agent, vec!["m1".into()]))
            .unwrap();
        q.edit(&u, "changed").unwrap();
        assert_eq!(q.get(&u).unwrap().text.as_deref(), Some("changed"));
        assert!(q.edit(&ag, "x").is_err());
        assert!(q.edit(&u, "  ").is_err());
        q.mark_delivering(&u).unwrap();
        assert!(q.edit(&u, "late").is_err(), "no edit once delivering");
    }

    #[test]
    fn cancel_any_queued_but_not_delivering() {
        let mut q = Queue::default();
        let a = q.add(p("a")).unwrap();
        let m = q
            .add(QueueItem::messages(QueueSource::Agent, vec!["m1".into()]))
            .unwrap();
        let c = q.cancel(&m).unwrap();
        assert_eq!(c.message_ids, ["m1"]);
        assert_eq!(q.get(&m).unwrap().state, ItemState::Cancelled);
        q.mark_delivering(&a).unwrap();
        assert!(q.cancel(&a).is_err());
        assert!(q.cancel("nope").is_err());
        assert_eq!(q.open_count(), 1);
    }

    #[test]
    fn move_up_down_top_stays_among_queued() {
        let mut q = Queue::default();
        let a = q.add(p("a")).unwrap();
        let b = q.add(p("b")).unwrap();
        let c = q.add(p("c")).unwrap();
        q.move_item(&c, MoveTo::Up).unwrap();
        assert_eq!(order(&q), [&a, &c, &b]);
        q.move_item(&b, MoveTo::Top).unwrap();
        assert_eq!(order(&q), [&b, &a, &c]);
        q.move_item(&b, MoveTo::Down).unwrap();
        assert_eq!(order(&q), [&a, &b, &c]);
        q.move_item(&c, MoveTo::Down).unwrap(); // already last: no change
        assert_eq!(order(&q), [&a, &b, &c]);
        // the delivering head cannot be passed
        q.mark_delivering(&a).unwrap();
        q.move_item(&c, MoveTo::Top).unwrap();
        assert_eq!(order(&q), [&a, &c, &b]);
        assert!(q.move_item(&a, MoveTo::Down).is_err());
    }

    fn order(q: &Queue) -> Vec<&str> {
        q.items.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn move_never_hops_over_a_failed_item() {
        let mut q = Queue::default();
        let a = q.add(p("a")).unwrap();
        let b = q.add(p("b")).unwrap();
        let c = q.add(p("c")).unwrap();
        q.items[1].state = ItemState::Failed;
        q.move_item(&c, MoveTo::Up).unwrap();
        q.move_item(&c, MoveTo::Top).unwrap();
        assert_eq!(order(&q), [&a, &b, &c]);
        q.move_item(&a, MoveTo::Down).unwrap();
        assert_eq!(order(&q), [&a, &b, &c]);
    }

    #[test]
    fn pause_resume_and_failed_blocks_until_retry() {
        let mut q = Queue::default();
        let a = q.add(p("a")).unwrap();
        q.pause(None);
        assert!(q.next_deliverable().is_none());
        q.resume();
        q.mark_delivering(&a).unwrap();
        q.mark_failed(&a, "no proof").unwrap();
        q.pause(Some("no proof".into()));
        q.resume();
        assert!(q.next_deliverable().is_none(), "failed item blocks");
        q.retry(&a).unwrap();
        assert_eq!(q.next_deliverable().unwrap().id, a);
        assert_eq!(q.get(&a).unwrap().attempts, 1);
    }

    #[test]
    fn cap_refuses_item_101_but_finished_items_do_not_count() {
        let mut q = Queue::default();
        for i in 0..QUEUE_CAP {
            q.add(p(&format!("m{i}"))).unwrap();
        }
        assert!(q.add(p("one too many")).is_err());
        let first = q.items[0].id.clone();
        q.cancel(&first).unwrap();
        assert!(q.add(p("fits now")).is_ok());
    }

    #[test]
    fn trailing_messages_item_merges_neighbours() {
        let mut q = Queue::default();
        q.add(QueueItem::messages(QueueSource::Agent, vec!["m1".into()]))
            .unwrap();
        q.trailing_messages_item()
            .unwrap()
            .message_ids
            .push("m2".into());
        assert_eq!(q.items[0].message_ids, ["m1", "m2"]);
        q.add(p("user prompt in between")).unwrap();
        assert!(q.trailing_messages_item().is_none());
    }

    #[test]
    fn survives_restart_and_delivering_goes_back_to_queued() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        let mut q = Queue::default();
        let a = q.add(p("a")).unwrap();
        let b = q.add(p("b")).unwrap();
        q.mark_delivering(&a).unwrap();
        q.pause(Some("why".into()));
        q.save(&l, "bob").unwrap();
        let back = Queue::load(&l, "bob").unwrap();
        assert!(back.is_paused());
        assert_eq!(back.failure_reason().as_deref(), Some("why"));
        assert_eq!(back.get(&a).unwrap().state, ItemState::Queued);
        assert_eq!(back.get(&b).unwrap().state, ItemState::Queued);
        assert!(Queue::load(&l, "nobody").unwrap().items.is_empty());
    }

    #[test]
    fn finished_history_is_trimmed() {
        let mut q = Queue::default();
        for i in 0..(FINISHED_KEEP + 5) {
            let id = q.add(p(&format!("m{i}"))).unwrap();
            q.mark_delivering(&id).unwrap();
            q.mark_delivered(&id).unwrap();
        }
        assert_eq!(q.items.len(), FINISHED_KEEP);
    }

    #[test]
    fn preview_collapses_whitespace_and_truncates() {
        let i = p("line one\n   line two is quite long indeed");
        assert_eq!(i.preview(100), "line one line two is quite long indeed");
        assert_eq!(i.preview(10).chars().count(), 10);
        assert!(i.preview(10).ends_with('…'));
    }

    // ---- milestone 5: pause reasons and forced delivery ----

    #[test]
    fn old_queue_file_loads_paused_as_user_or_delivery_failed() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        std::fs::create_dir_all(l.agent("a").dir()).unwrap();
        std::fs::write(l.agent("a").queue(), r#"{"paused":true,"items":[]}"#).unwrap();
        let q = Queue::load(&l, "a").unwrap();
        assert_eq!(q.strongest_pause(), Some(PauseKind::User));
        std::fs::create_dir_all(l.agent("b").dir()).unwrap();
        std::fs::write(
            l.agent("b").queue(),
            r#"{"paused":true,"pause_reason":"no proof","items":[{"id":"q1","source":"user","kind":"prompt","text":"x","state":"queued","added_at":"t"}]}"#,
        )
        .unwrap();
        let q = Queue::load(&l, "b").unwrap();
        assert_eq!(q.strongest_pause(), Some(PauseKind::DeliveryFailed));
        assert_eq!(q.failure_reason().as_deref(), Some("no proof"));
        assert_eq!(
            q.items[0].delivery,
            Delivery::Idle,
            "old items load as idle"
        );
        q.save(&l, "b").unwrap();
        let raw = std::fs::read_to_string(l.agent("b").queue()).unwrap();
        assert!(raw.contains("pauseReasons") && !raw.contains("\"paused\""));
    }

    #[test]
    fn pause_reasons_are_independent() {
        let mut q = Queue::default();
        let a = q.add(p("a")).unwrap();
        for k in [PauseKind::User, PauseKind::Budget, PauseKind::Limit] {
            q.add_pause(k, None, None);
        }
        q.add_pause(PauseKind::Budget, Some("again".into()), None);
        assert_eq!(q.pause_reasons.len(), 3, "one entry per reason");
        assert_eq!(q.strongest_pause(), Some(PauseKind::Limit));
        q.resume(); // the user's resume clears only the user's reasons
        assert!(q.has_pause(PauseKind::Budget) && q.has_pause(PauseKind::Limit));
        assert!(q.next_deliverable().is_none());
        assert!(q.remove_pause(PauseKind::Limit));
        assert!(q.next_deliverable().is_none(), "budget still blocks");
        assert!(q.remove_pause(PauseKind::Budget));
        assert_eq!(
            q.next_deliverable().unwrap().id,
            a,
            "runs only when none blocks"
        );
        assert!(!q.remove_pause(PauseKind::Budget));
    }

    #[test]
    fn constrain_holds_everything_but_allowed_items() {
        let mut q = Queue::default();
        q.add(QueueItem::messages(QueueSource::Agent, vec!["m1".into()]))
            .unwrap();
        let user = q.add(p("from the user")).unwrap();
        q.add_pause(PauseKind::Constrain, None, None);
        assert!(q.is_paused() && !q.blocks_all());
        let allow = |i: &QueueItem| i.source == QueueSource::User;
        assert_eq!(q.next_deliverable_where(allow).unwrap().id, user);
        q.mark_delivering(&user).unwrap();
        assert!(q.next_deliverable_where(allow).is_none(), "one at a time");
        q.mark_delivered(&user).unwrap();
        assert!(
            q.next_deliverable_where(allow).is_none(),
            "the agent item stays held"
        );
        q.add_pause(PauseKind::User, None, None);
        assert!(
            q.next_deliverable_where(|_| true).is_none(),
            "another reason blocks all"
        );
    }

    #[test]
    fn forced_item_goes_ahead_of_the_queue() {
        let mut q = Queue::default();
        let a = q.add(p("waits")).unwrap();
        let n = q
            .add_front(QueueItem::now_prompt(QueueSource::App, "now"))
            .unwrap();
        assert_eq!(q.next_deliverable().unwrap().id, n);
        q.mark_delivering(&n).unwrap();
        assert!(q.next_deliverable().is_none());
        q.mark_delivered(&n).unwrap();
        assert_eq!(q.next_deliverable().unwrap().id, a);
        let raw = serde_json::to_string(&QueueItem::now_prompt(QueueSource::App, "x")).unwrap();
        assert!(raw.contains("\"delivery\":\"now\""));
        assert!(!serde_json::to_string(&p("y")).unwrap().contains("delivery"));
    }

    #[test]
    fn nonblocking_skips_failed_items_respects_delivering_constrain_and_retry() {
        let mut q = Queue::default();
        let a = q.add(p("first")).unwrap();
        let ag = q
            .add(QueueItem::messages(QueueSource::Agent, vec!["m1".into()]))
            .unwrap();
        let b = q.add(p("second")).unwrap();
        let c = q.add(p("third")).unwrap();

        q.mark_delivering(&a).unwrap();
        q.mark_failed(&a, "no proof").unwrap();
        assert_eq!(q.failed_count(), 1);

        // Blocking mode (skip_failed = false): failed head blocks everything.
        assert!(q.next_deliverable_with(false, |_| true).is_none());

        // Non-blocking mode (skip_failed = true): skips `a` and picks `ag` (next Queued).
        assert_eq!(q.next_deliverable_with(true, |_| true).unwrap().id, ag);

        // Constrain interaction: skips `a` (Failed) and `ag` (not allowed), picks `b` (User).
        q.add_pause(PauseKind::Constrain, None, None);
        let allow = |i: &QueueItem| i.source == QueueSource::User;
        assert!(q.next_deliverable_with(false, allow).is_none());
        assert_eq!(q.next_deliverable_with(true, allow).unwrap().id, b);

        // Delivering mutual exclusion: one item per turn still holds when `b` is delivering.
        q.mark_delivering(&b).unwrap();
        assert!(q.next_deliverable_with(true, allow).is_none());
        q.mark_delivered(&b).unwrap();
        assert_eq!(q.next_deliverable_with(true, allow).unwrap().id, c);

        // Retry puts `a` back to Queued ahead of `c` in array order.
        q.retry(&a).unwrap();
        assert_eq!(q.failed_count(), 0);
        assert_eq!(q.next_deliverable_with(true, allow).unwrap().id, a);
    }

    #[test]
    fn cancelled_pause_blocks_normal_allows_steer_and_lifts_on_resume() {
        let mut q = Queue::default();
        let a = q.add(p("waiting")).unwrap();
        q.add_pause(PauseKind::Cancelled, Some("turn cancelled".into()), None);
        assert_eq!(PauseKind::Cancelled.name(), "cancelled");
        assert!(PauseKind::User < PauseKind::Cancelled);
        assert_eq!(
            serde_json::to_string(&PauseKind::Cancelled).unwrap(),
            "\"cancelled\""
        );
        assert!(q.blocks_all(), "cancelled blocks automatic delivery");
        assert!(!q.blocks_steer(), "cancelled must not block Steer");
        assert!(q.next_deliverable().is_none());

        // User + Limit together: Cancelled does not mask stronger pause; resume lifts Cancelled
        // and User, keeps Limit.
        q.add_pause(PauseKind::Limit, None, None);
        assert!(q.blocks_steer());
        assert_eq!(q.strongest_pause(), Some(PauseKind::Limit));
        q.resume();
        assert!(!q.has_pause(PauseKind::Cancelled));
        assert!(q.has_pause(PauseKind::Limit));

        q.remove_pause(PauseKind::Limit);
        q.add_pause(PauseKind::Cancelled, None, None);
        q.resume();
        assert!(!q.has_pause(PauseKind::Cancelled));
        assert_eq!(q.next_deliverable().unwrap().id, a);
    }

    #[test]
    fn queue_item_prd_id_is_backward_compatible() {
        let old_json = r#"{"id":"q-1","source":"user","kind":"prompt","text":"hi","state":"queued","added_at":"2026-12-20T00:00:00Z"}"#;
        let old: QueueItem = serde_json::from_str(old_json).unwrap();
        assert_eq!(old.prd_id, None);
        let ser_old = serde_json::to_string(&old).unwrap();
        assert!(!ser_old.contains("prd_id"));

        let mut item = p("build feature");
        item.prd_id = Some("PRD-3".into());
        let ser_new = serde_json::to_string(&item).unwrap();
        assert!(ser_new.contains("\"prd_id\":\"PRD-3\""));
        let round: QueueItem = serde_json::from_str(&ser_new).unwrap();
        assert_eq!(round.prd_id.as_deref(), Some("PRD-3"));
    }
}
