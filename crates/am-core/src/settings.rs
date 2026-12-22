//! `settings.json`: temps switch, caps, ticket prefix, provider commands.

use crate::error::Result;
use crate::fsutil::{atomic_write_json, read_json};
use crate::layout::FloorLayout;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FloorSettings {
    /// User switch: when false, temps are not started (requests stay held).
    pub temps_enabled: bool,
    /// Cap on temps running at once.
    pub max_temps: u32,
    /// Ticket key prefix (three letters).
    pub key_prefix: String,
    /// Counter for ticket keys (used from milestone 2).
    pub next_ticket: u64,
    /// Provider name -> command line override (empty = default lookup).
    pub provider_commands: BTreeMap<String, String>,
    /// Memory size cap in bytes (milestone 3).
    pub memory_cap_bytes: u64,
    /// Provider and model of the orchestrator `lead` created when a folder opens.
    pub lead_provider: String,
    pub lead_model: String,
    /// `SetLeadModel` changed the lead defaults after the orchestrator's record was last set: the
    /// next restart applies them, then clears this. Saved, so it survives an app restart.
    pub lead_defaults_pending: bool,
    /// Provider used for a temp whose request names none.
    pub default_provider: String,
    pub default_temp_model: String,
    /// Circuit breaker thresholds (milestone 5).
    #[serde(default)]
    pub breaker_rules: crate::breaker::BreakerRules,
    /// Attachment limits per message (milestone 6).
    #[serde(default)]
    pub attachment_limits: crate::attachment::AttachmentLimits,
    /// Days the chat keeps the copies of a post's attachments (milestone 7).
    pub chat_attachment_days: u32,
    /// Ask before a post to the whole floor wakes every agent (milestone 7).
    pub chat_confirm_floor_post: bool,
    /// Write each agent's activity log (milestone 12, F20.4f).
    pub activity_on: bool,
    /// Longest stored tool input in characters (milestone 12, F20.2d).
    pub activity_input_chars: usize,
    /// Orchestrator auto-sleep idle window in minutes (`0` = Off, default 30, M23c).
    pub auto_sleep_minutes: u32,
    /// Guardrails fallback when the orchestrator hits its usage limit (M23d).
    pub lead_limit_fallback: crate::handoff::LeadLimitFallback,
}

impl Default for FloorSettings {
    fn default() -> Self {
        Self {
            temps_enabled: true,
            max_temps: 3,
            key_prefix: "AMN".into(),
            next_ticket: 1,
            provider_commands: BTreeMap::new(),
            memory_cap_bytes: 32 * 1024,
            lead_provider: "claude".into(),
            lead_model: "sonnet".into(),
            lead_defaults_pending: false,
            default_provider: "claude".into(),
            default_temp_model: "sonnet".into(),
            breaker_rules: crate::breaker::BreakerRules::default(),
            attachment_limits: crate::attachment::AttachmentLimits::default(),
            chat_attachment_days: 30,
            chat_confirm_floor_post: true,
            activity_on: true,
            activity_input_chars: 2000,
            auto_sleep_minutes: crate::sleep::DEFAULT_AUTO_SLEEP_MINUTES,
            lead_limit_fallback: crate::handoff::LeadLimitFallback::default(),
        }
    }
}

impl FloorSettings {
    /// Derive a three letter prefix from a folder name: `AgentMonitor` gives `AMN`.
    pub fn prefix_for(folder_name: &str) -> String {
        let letters: Vec<char> = folder_name
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .collect();
        if letters.is_empty() {
            return "AMN".into();
        }
        let upper: Vec<char> = letters.iter().map(|c| c.to_ascii_uppercase()).collect();
        // Word starts first (first letter and each capital), then consonants, then any letter.
        let mut used = vec![false; letters.len()];
        let mut picks: Vec<usize> = Vec::new();
        for (i, c) in letters.iter().enumerate() {
            if i == 0 || c.is_ascii_uppercase() {
                picks.push(i);
                used[i] = true;
            }
        }
        let last = picks.last().copied().unwrap_or(0);
        let order: Vec<usize> = (last + 1..upper.len()).chain(0..=last).collect();
        for &i in &order {
            if !used[i] && !"AEIOU".contains(upper[i]) {
                picks.push(i);
                used[i] = true;
            }
        }
        for &i in &order {
            if !used[i] {
                picks.push(i);
                used[i] = true;
            }
        }
        picks.truncate(3);
        picks.sort_unstable(); // keep original order: AgentMonitor -> A, M, N (M o N)
        picks.into_iter().map(|i| upper[i]).collect()
    }

    pub fn load(layout: &FloorLayout) -> Result<Self> {
        let p = layout.settings();
        if !p.exists() {
            let mut s = Self::default();
            if let Some(n) = layout.project().file_name() {
                s.key_prefix = Self::prefix_for(&n.to_string_lossy());
            }
            return Ok(s);
        }
        read_json(&p)
    }

    pub fn save(&self, layout: &FloorLayout) -> Result<()> {
        atomic_write_json(&layout.settings(), self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix() {
        assert_eq!(FloorSettings::prefix_for("AgentMonitor"), "AMN");
        assert_eq!(FloorSettings::prefix_for("shop"), "SHP");
        assert_eq!(FloorSettings::prefix_for("42"), "AMN");
    }

    #[test]
    fn missing_fields_use_defaults() {
        let s: FloorSettings = serde_json::from_str(r#"{"maxTemps": 5}"#).unwrap();
        assert_eq!(s.max_temps, 5);
        assert!(s.temps_enabled);
    }

    #[test]
    fn settings_written_before_milestone_7_load_with_chat_defaults() {
        let s: FloorSettings =
            serde_json::from_str(r#"{"maxTemps": 2, "keyPrefix": "ABC"}"#).unwrap();
        assert_eq!(s.chat_attachment_days, 30);
        assert!(s.chat_confirm_floor_post);
    }

    #[test]
    fn older_settings_load_with_activity_defaults() {
        let s: FloorSettings = serde_json::from_str(r#"{"maxTemps": 2}"#).unwrap();
        assert!(s.activity_on);
        assert_eq!(s.activity_input_chars, 2000);
        assert_eq!(s.auto_sleep_minutes, 30);
        assert_eq!(
            s.lead_limit_fallback,
            crate::handoff::LeadLimitFallback::OneClick
        );
    }

    #[test]
    fn lead_limit_fallback_round_trips_camel_and_kebab_case() {
        let d = crate::testutil::tempdir();
        let l = FloorLayout::new(&d);
        let mut s = FloorSettings::load(&l).unwrap();
        assert_eq!(
            s.lead_limit_fallback,
            crate::handoff::LeadLimitFallback::OneClick
        );
        s.lead_limit_fallback = crate::handoff::LeadLimitFallback::Automatic;
        s.save(&l).unwrap();
        let loaded = FloorSettings::load(&l).unwrap();
        assert_eq!(
            loaded.lead_limit_fallback,
            crate::handoff::LeadLimitFallback::Automatic
        );
        let json = serde_json::to_value(&loaded).unwrap();
        assert_eq!(json["leadLimitFallback"], "automatic");
    }

    #[test]
    fn auto_sleep_minutes_round_trips_zero_and_custom() {
        let d = crate::testutil::tempdir();
        let l = FloorLayout::new(&d);
        let mut s = FloorSettings::load(&l).unwrap();
        assert_eq!(s.auto_sleep_minutes, 30);
        s.auto_sleep_minutes = 0;
        s.save(&l).unwrap();
        let loaded = FloorSettings::load(&l).unwrap();
        assert_eq!(loaded.auto_sleep_minutes, 0);
        let json = serde_json::to_value(&loaded).unwrap();
        assert_eq!(json["autoSleepMinutes"], 0);
    }

    #[test]
    fn round_trip() {
        let d = crate::testutil::tempdir();
        let l = FloorLayout::new(&d);
        let mut s = FloorSettings::load(&l).unwrap();
        s.temps_enabled = false;
        s.save(&l).unwrap();
        assert!(!FloorSettings::load(&l).unwrap().temps_enabled);
    }
}
