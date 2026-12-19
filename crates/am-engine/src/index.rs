//! The message index (M2-B01, review item L8): the engine keeps every agent's message list in
//! memory and sends changes as events, so the UI never reads floor files.

use crate::api::{DeliveryStatus, EngineEvent, MessageRecord};
use crate::floor::Floor;
use am_core::{message, Act, Message};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// Per agent: everything it received and sent, oldest first (sorted by message id).
pub type MessageIndex = Arc<Mutex<HashMap<String, Vec<MessageRecord>>>>;

pub(crate) fn inbox_status(m: &Message) -> DeliveryStatus {
    if m.act == Act::Note && m.delivery != am_core::queue::Delivery::Now {
        DeliveryStatus::Batched
    } else {
        DeliveryStatus::WakePending
    }
}

impl Floor {
    /// Read the three message folders of every agent once, at open.
    pub(crate) fn index_load_all(&mut self) {
        let ids: Vec<String> = self.registry.agents.iter().map(|a| a.id.clone()).collect();
        for id in ids {
            self.index_load_agent(&id);
        }
    }

    fn index_load_agent(&mut self, agent: &str) {
        let mut out: Vec<MessageRecord> = vec![];
        let mut push = |list: Vec<Message>, status: Option<DeliveryStatus>| {
            for m in list {
                out.push(MessageRecord {
                    agent: agent.to_owned(),
                    status: status.unwrap_or_else(|| inbox_status(&m)),
                    message: m,
                });
            }
        };
        push(
            message::list_inbox(&self.layout, agent).unwrap_or_default(),
            None,
        );
        push(
            message::list_inbox_done(&self.layout, agent).unwrap_or_default(),
            Some(DeliveryStatus::Handled),
        );
        push(
            message::list_sent(&self.layout, agent).unwrap_or_default(),
            Some(DeliveryStatus::Sent),
        );
        out.sort_by(|a, b| a.message.id.cmp(&b.message.id));
        self.index.lock().unwrap().insert(agent.to_owned(), out);
    }

    /// Add or replace one entry (by message id) and tell the UI.
    pub(crate) fn index_upsert(&self, agent: &str, message: &Message, status: DeliveryStatus) {
        let rec = MessageRecord {
            agent: agent.to_owned(),
            message: message.clone(),
            status,
        };
        {
            let mut idx = self.index.lock().unwrap();
            let list = idx.entry(agent.to_owned()).or_default();
            // Sent and received copies of one id can both exist in one list only for a message
            // an agent sends to itself, which the router refuses; match on id and status class.
            let sent = status == DeliveryStatus::Sent;
            match list.binary_search_by(|r| r.message.id.cmp(&message.id)) {
                Ok(i) if (list[i].status == DeliveryStatus::Sent) == sent => list[i] = rec.clone(),
                Ok(i) => list.insert(i, rec.clone()),
                Err(i) => list.insert(i, rec.clone()),
            }
        }
        self.emit(EngineEvent::MessageUpdate(rec));
    }

    pub(crate) fn index_status(&self, agent: &str, id: &str, status: DeliveryStatus) {
        let rec = {
            let mut idx = self.index.lock().unwrap();
            idx.get_mut(agent).and_then(|list| {
                list.iter_mut()
                    .find(|r| r.message.id == id && r.status != DeliveryStatus::Sent)
                    .map(|r| {
                        r.status = status;
                        r.clone()
                    })
            })
        };
        if let Some(r) = rec {
            self.emit(EngineEvent::MessageUpdate(r));
        }
    }

    pub(crate) fn index_drop_agent(&self, agent: &str) {
        self.index.lock().unwrap().remove(agent);
    }

    /// Messages in the inbox that are not yet handled, oldest first.
    pub(crate) fn inbox_records(&self, agent: &str) -> Vec<MessageRecord> {
        self.index
            .lock()
            .unwrap()
            .get(agent)
            .map(|l| {
                l.iter()
                    .filter(|r| {
                        matches!(
                            r.status,
                            DeliveryStatus::WakePending | DeliveryStatus::Batched
                        )
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn index_backlog(&self, agent: &str) -> usize {
        self.inbox_records(agent).len()
    }

    /// Keep the index true to the folder: files that appeared without the engine (or vanished)
    /// are picked up. Listing names only, so it is cheap.
    pub(crate) fn index_sync_inbox(&mut self, agent: &str) {
        let dir = self.layout.agent(agent).inbox();
        let on_disk: HashSet<String> = message::json_files(&dir)
            .iter()
            .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect();
        let known: HashSet<String> = self
            .inbox_records(agent)
            .into_iter()
            .map(|r| r.message.id)
            .collect();
        for id in on_disk.difference(&known) {
            if let Ok(m) = message::read_message(&dir.join(format!("{id}.json"))) {
                self.index_upsert(agent, &m, inbox_status(&m));
            }
        }
        for id in known.difference(&on_disk) {
            // Gone from the inbox without the engine moving it: someone filed it.
            self.index_status(agent, id, DeliveryStatus::Handled);
        }
    }

    /// Move printed messages to `inbox\.done` and mark them handled.
    pub(crate) fn file_done(&self, agent: &str, ids: &[String]) {
        for id in ids {
            {
                let res = message::mark_inbox_done(&self.layout, agent, id);
                self.note_err("router.file", None, "file a handled inbox message", res)
            };
            self.index_status(agent, id, DeliveryStatus::Handled);
        }
    }

    /// Move cancelled messages to `inbox\.cancelled`, mark them cancelled, and refresh any
    /// linked chat post (M23a-B04).
    pub(crate) fn file_cancelled(&self, agent: &str, ids: &[String]) {
        for id in ids {
            {
                let res = message::mark_inbox_cancelled(&self.layout, agent, id);
                self.note_err("router.file", None, "file a cancelled inbox message", res);
            }
            self.index_status(agent, id, DeliveryStatus::Cancelled);
            if let Some(pid) = self.chat.store.find_by_message(id).map(|p| p.id.clone()) {
                self.emit_post(&pid);
            }
        }
    }
}
