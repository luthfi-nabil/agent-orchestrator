//! Per-agent and chat composer prompt history (`M14.2`, AC-5).
//!
//! Pure data model, deduplication/capping rules, and atomic JSON persistence under
//! `.agentmonitor/agents/<id>/prompt-history.json` and `.agentmonitor/chat/prompt-history.json`.

use crate::error::Result;
use crate::fsutil::{atomic_write_json, read_json};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Maximum number of prompt history entries retained per target.
pub const PROMPT_HISTORY_CAP: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PromptHistory {
    /// Sent prompts in chronological order (oldest first, newest last).
    pub entries: Vec<String>,
}

impl PromptHistory {
    /// Record a sent prompt. Ignores blank/whitespace-only text, deduplicates by moving repeats
    /// to the most-recent position (end), and enforces [`PROMPT_HISTORY_CAP`].
    /// Returns `true` if `entries` was modified.
    pub fn push(&mut self, text: &str) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return false;
        }
        self.entries.retain(|e| e != trimmed);
        self.entries.push(trimmed.to_owned());
        if self.entries.len() > PROMPT_HISTORY_CAP {
            let drop = self.entries.len() - PROMPT_HISTORY_CAP;
            self.entries.drain(..drop);
        }
        true
    }

    /// Load prompt history from `path`. A missing file returns an empty default.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        read_json(path)
    }

    /// Atomically save prompt history to `path`.
    pub fn save(&self, path: &Path) -> Result<()> {
        atomic_write_json(path, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;

    #[test]
    fn push_ignores_blank_trims_dedups_and_caps_at_200() {
        let mut h = PromptHistory::default();
        assert!(!h.push(""));
        assert!(!h.push("   \n\t  "));
        assert!(h.entries.is_empty());

        assert!(h.push("  first prompt  "));
        assert!(h.push("second prompt"));
        assert!(h.push("first prompt\n"));
        assert_eq!(h.entries, vec!["second prompt", "first prompt"]);

        for i in 0..210 {
            assert!(h.push(&format!("item-{i}")));
        }
        assert_eq!(h.entries.len(), PROMPT_HISTORY_CAP);
        assert_eq!(h.entries.first().map(String::as_str), Some("item-10"));
        assert_eq!(h.entries.last().map(String::as_str), Some("item-209"));
    }

    #[test]
    fn load_missing_returns_empty_and_save_roundtrips() {
        let dir = tempdir();
        let path = dir.join("nested").join("prompt-history.json");
        let empty = PromptHistory::load(&path).unwrap();
        assert!(empty.entries.is_empty());

        let mut h = PromptHistory::default();
        h.push("alpha");
        h.push("beta\nline 2");
        h.save(&path).unwrap();

        let back = PromptHistory::load(&path).unwrap();
        assert_eq!(back, h);

        // Legacy empty JSON object loads cleanly via #[serde(default)].
        std::fs::write(&path, "{}").unwrap();
        assert_eq!(
            PromptHistory::load(&path).unwrap(),
            PromptHistory::default()
        );
    }
}
