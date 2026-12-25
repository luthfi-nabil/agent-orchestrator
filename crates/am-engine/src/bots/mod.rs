//! App-wide control lane. The Off implementation performs no I/O.
pub mod api;
mod auth;
mod commands;
mod discord;
mod dispatch;
pub(crate) mod engine;
#[cfg(test)]
mod fixtures;
pub(crate) mod receipts;
#[cfg(test)]
mod rows;
mod service;
mod settings;
mod slack;
mod storage;
mod telegram;
mod transport;

use api::*;
use engine::Bridge;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
};
type Vault = Arc<dyn crate::secrets::SecretStore>;
type Events = Arc<Mutex<Vec<BotEvent>>>;
#[derive(Default)]
pub(crate) struct BotHub {
    pub bridge: Arc<Bridge>,
    root: Option<PathBuf>,
    vault: Option<Vault>,
    pending: Events,
    fence: Arc<AtomicU64>,
    control: Mutex<Option<SyncSender<(u64, BotCommand)>>>,
}
fn publish(events: &Events, e: BotEvent) {
    let mut rows = events.lock().unwrap();
    if matches!(e, BotEvent::Snapshot(_)) {
        rows.retain(|x| !matches!(x, BotEvent::Snapshot(_)))
    }
    if rows.len() < 128 {
        rows.push(e)
    }
}
impl BotHub {
    pub fn new(path: Option<&Path>, vault: Option<Vault>) -> Self {
        Self {
            root: path.and_then(Path::parent).map(|d| d.join("bots")),
            vault,
            bridge: Default::default(),
            pending: Default::default(),
            fence: Default::default(),
            control: Default::default(),
        }
    }
    pub fn start(&self) {
        let Some(root) = &self.root else {
            self.snapshot();
            return;
        };
        let mut lane = self.control.lock().unwrap();
        if lane.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(128);
        let events = self.pending.clone();
        let engine = self.bridge.attach(self.fence.clone());
        let root = root.clone();
        let store = self.vault.clone();
        let thread = std::thread::Builder::new()
            .name("bot-storage".into())
            .spawn(move || {
                service::run(
                    root,
                    store.unwrap_or_else(crate::secrets::default_store),
                    events,
                    engine,
                    rx,
                );
            });
        if thread.is_ok() {
            *lane = Some(tx)
        } else {
            service::failed(&self.pending, "Bot worker unavailable")
        }
    }
    fn snapshot(&self) {
        publish(
            &self.pending,
            BotEvent::Snapshot(ConnectionsView::default()),
        )
    }
    pub fn command(&self, cmd: BotCommand) -> Result<(), Busy> {
        let lane = self.control.lock().unwrap();
        if let Some(tx) = lane.as_ref() {
            let revision_write =
                !matches!(cmd, BotCommand::Test { .. } | BotCommand::Refresh { .. });
            let epoch = if !revision_write {
                self.fence.load(Ordering::Acquire)
            } else {
                self.fence.fetch_add(1, Ordering::AcqRel) + 1
            };
            if tx.try_send((epoch, cmd)).is_err() {
                // No control was admitted. Restore the fence while still holding the single producer lock.
                if revision_write {
                    self.fence.fetch_sub(1, Ordering::AcqRel);
                }
                return Err(Busy);
            }
            return Ok(());
        }
        if matches!(cmd, BotCommand::Refresh { .. }) {
            self.snapshot();
            return Ok(());
        }
        let mut pending = self.pending.lock().unwrap();
        if pending.len() >= 128 {
            return Err(Busy);
        }
        pending.push(BotEvent::Refused {
            request_id: cmd.request_id(),
            reason: "Unavailable".into(),
        });
        Ok(())
    }
    pub fn events(&self) -> Vec<BotEvent> {
        std::mem::take(&mut *self.pending.lock().unwrap())
    }
}
impl Drop for BotHub {
    fn drop(&mut self) {
        self.fence.fetch_add(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, EngineConfig};

    #[test]
    fn no_tabs_off_and_independent_of_floor_events() {
        let (engine, mut floors) = Engine::start(EngineConfig::default());
        assert!(engine.restore_tabs().is_empty());
        assert!(engine.bot_events().is_empty());
        engine.start_bots();
        engine.start_bots();
        let off = ConnectionsView::default();
        assert_eq!(off.cards.len(), 3);
        assert!(off
            .cards
            .iter()
            .all(|c| c.state == BotState::Off && !c.enabled && !c.configured));
        assert_eq!(engine.bot_events(), [BotEvent::Snapshot(off)]);
        engine
            .bot_command(BotCommand::Refresh { request_id: 1 })
            .unwrap();
        engine
            .bot_command(BotCommand::Test {
                platform: Platform::Discord,
                request_id: 2,
                revision: 0,
                credentials: None,
            })
            .unwrap();
        assert!(matches!(engine.bot_events().as_slice(),
            [BotEvent::Snapshot(_), BotEvent::Refused { request_id: 2, reason }] if reason == "Unavailable"));
        assert!(engine.bot_events().is_empty());
        assert!(floors.try_recv().is_err());
        engine.shutdown();
    }

    #[test]
    fn full_control_lane_reports_busy_and_recovers() {
        let hub = BotHub::default();
        let remove = || BotCommand::Remove {
            platform: Platform::Slack,
            request_id: 1,
            revision: 0,
        };
        for _ in 0..128 {
            hub.command(remove()).unwrap();
        }
        assert_eq!(hub.command(remove()), Err(Busy));
        assert_eq!(hub.events().len(), 128);
        hub.command(remove()).unwrap();
    }
}
