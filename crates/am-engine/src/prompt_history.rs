//! Per-agent and chat prompt history in the engine (`M14.2`, AC-5).
//!
//! `Floor::prompt_history_load` answers UI lazy-load requests; `Floor::record_prompt_history`
//! appends sent user prompts (composer Send/Steer and Chat posts) atomically and emits the
//! updated history list.

use crate::api::EngineEvent;
use crate::floor::Floor;
use am_core::prompt_history::PromptHistory;
use std::path::PathBuf;

const CHAT_TARGET: &str = "chat";

impl Floor {
    fn prompt_history_path(&self, target: &str) -> Option<PathBuf> {
        if target == CHAT_TARGET {
            Some(self.layout.chat_prompt_history())
        } else if self.registry.get(target).is_some() {
            Some(self.layout.agent(target).prompt_history())
        } else {
            None
        }
    }

    /// Load prompt history for `target` (agent id or `"chat"`) and emit `EngineEvent::PromptHistory`.
    pub(crate) fn prompt_history_load(&self, target: &str) {
        let Some(path) = self.prompt_history_path(target) else {
            self.fault(
                "floor.unknown_agent",
                None,
                format!("unknown prompt history target `{target}`"),
            );
            return;
        };
        let entries = match PromptHistory::load(&path) {
            Ok(h) => h.entries,
            Err(e) => {
                self.fault(
                    "floor.file_corrupt",
                    (target != CHAT_TARGET).then_some(target),
                    format!("cannot load prompt history for {target}: {e}"),
                );
                Vec::new()
            }
        };
        self.emit(EngineEvent::PromptHistory {
            target: target.to_owned(),
            entries,
        });
    }

    /// Append `text` to `target`'s prompt history, save atomically, and emit the updated list.
    pub(crate) fn record_prompt_history(&self, target: &str, text: &str) {
        let Some(path) = self.prompt_history_path(target) else {
            return;
        };
        let mut h = PromptHistory::load(&path).unwrap_or_default();
        if !h.push(text) {
            return;
        }
        let agent = (target != CHAT_TARGET).then_some(target);
        if self.note_err(
            "floor.file_write",
            agent,
            "save prompt history",
            h.save(&path),
        ) {
            self.emit(EngineEvent::PromptHistory {
                target: target.to_owned(),
                entries: h.entries,
            });
        }
    }
}
