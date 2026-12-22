//! `<floor>/fleet.json` schema and serialization (plan.md section 3.9, M5-B08, F8.3a–c).

use crate::breaker::BreakerLevel;
use crate::budget::BudgetPeriod;
use crate::error::Result;
use crate::fsutil::atomic_write_json;
use crate::layout::FloorLayout;
use crate::limits::LimitStatus;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetBudget {
    pub limit: u64,
    pub used: Option<u64>,
    pub pct: Option<u8>,
}

impl FleetBudget {
    pub fn new(limit: u64, used: Option<u64>) -> Self {
        let pct = match used {
            Some(u) if limit > 0 => Some(((u * 100) / limit).min(255) as u8),
            _ => None,
        };
        Self { limit, used, pct }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetLimitEntry {
    pub provider: String,
    pub status: LimitStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FleetAgentLimit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub window: Option<String>,
    pub used_pct: Option<u8>,
    pub resets_at: Option<String>,
}

fn unknown_source() -> String {
    "unknown".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetAgent {
    pub id: String,
    pub name: String,
    pub role: String,
    pub provider: String,
    /// The model shown for the agent: the detected one, else the configured one.
    pub model: String,
    /// The model set when the agent was made (what the registry holds).
    #[serde(default)]
    pub model_configured: String,
    /// The model the CLI really runs (name as the CLI shows it); `null` when nothing was found.
    #[serde(default)]
    pub model_detected: Option<String>,
    /// Where `model_detected` came from: `telemetry`, `screen` or `unknown`.
    #[serde(default = "unknown_source")]
    pub model_source: String,
    pub is_temp: bool,
    /// `"archived" | "handed-off" | "sleeping" | "stopped" | "paused" | "active" | "idle"`
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<crate::lifecycle::StopReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handed_off_to: Option<String>,
    pub pause_reasons: Vec<String>,
    pub breaker_level: BreakerLevel,
    pub context_pct: Option<u8>,
    pub cost_usd: Option<f64>,
    pub budget: FleetBudget,
    pub limit: FleetAgentLimit,
    pub inbox_waiting: usize,
    pub queue_depth: usize,
    pub last_active: Option<String>,
    pub last_tool: Option<String>,
    /// Effective skip-permissions value (F21.5c); missing in old files means false.
    #[serde(default)]
    pub skip_permissions: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetSnapshot {
    pub schema: u32,
    pub written_at: String,
    pub floor: String,
    pub budget_period: BudgetPeriod,
    pub floor_budget: FleetBudget,
    pub limits: Vec<FleetLimitEntry>,
    pub agents: Vec<FleetAgent>,
}

impl FleetSnapshot {
    pub fn save(&self, layout: &FloorLayout) -> Result<()> {
        atomic_write_json(&layout.fleet(), self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fleet_snapshot_serializes_null_for_missing_numbers_never_zero() {
        let snap = FleetSnapshot {
            schema: 1,
            written_at: "2026-11-15T06:58:12Z".into(),
            floor: "D:\\proj".into(),
            budget_period: BudgetPeriod::Rolling5h,
            floor_budget: FleetBudget::new(4_000_000, Some(800_000)),
            limits: vec![FleetLimitEntry {
                provider: "gemini".into(),
                status: LimitStatus::NotApplicable,
                group: None,
                window: None,
                used_pct: None,
                resets_at: None,
                checked_at: None,
                stale: None,
            }],
            agents: vec![FleetAgent {
                id: "worker".into(),
                name: "Worker".into(),
                role: "dev".into(),
                provider: "antigravity".into(),
                model: "gemini-4-hydrogen".into(),
                model_configured: "gemini-4-hydrogen".into(),
                model_detected: None,
                model_source: "unknown".into(),
                is_temp: false,
                state: "idle".into(),
                stop_reason: None,
                sleep_at: None,
                handed_off_to: None,
                pause_reasons: vec![],
                breaker_level: BreakerLevel::None,
                context_pct: None,
                cost_usd: None,
                budget: FleetBudget::new(600_000, None),
                limit: FleetAgentLimit {
                    group: Some("Gemini Models".into()),
                    window: None,
                    used_pct: None,
                    resets_at: None,
                },
                inbox_waiting: 0,
                queue_depth: 0,
                last_active: None,
                last_tool: None,
                skip_permissions: false,
            }],
        };
        let v = serde_json::to_value(&snap).unwrap();
        assert_eq!(v["floorBudget"]["pct"], 20);
        assert!(v["agents"][0]["budget"]["used"].is_null());
        assert!(v["agents"][0]["budget"]["pct"].is_null());
        assert!(v["agents"][0]["limit"]["usedPct"].is_null());
        // The model fields: configured, detected (null when unknown) and the source.
        assert_eq!(v["agents"][0]["modelConfigured"], "gemini-4-hydrogen");
        assert!(v["agents"][0]["modelDetected"].is_null());
        assert_eq!(v["agents"][0]["modelSource"], "unknown");
    }

    #[test]
    fn an_old_fleet_file_without_the_model_fields_still_loads() {
        let mut v = serde_json::json!({
            "id": "a", "name": "A", "role": "r", "provider": "claude", "model": "sonnet",
            "isTemp": false, "state": "idle", "pauseReasons": [], "breakerLevel": "none",
            "contextPct": null, "costUsd": null,
            "budget": { "limit": 1, "used": null, "pct": null, "resetsAt": null },
            "limit": { "window": null, "usedPct": null, "resetsAt": null },
            "inboxWaiting": 0, "queueDepth": 0, "lastActive": null, "lastTool": null
        });
        let a: FleetAgent = serde_json::from_value(v.take()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(a.model_configured, "");
        assert_eq!(a.model_detected, None);
        assert_eq!(a.model_source, "unknown");
        assert_eq!(a.stop_reason, None);
        assert_eq!(a.sleep_at, None);
        assert_eq!(a.handed_off_to, None);
    }

    #[test]
    fn fleet_agent_serializes_lifecycle_fields_when_present() {
        let a = FleetAgent {
            id: "dev".into(),
            name: "Dev".into(),
            role: "r".into(),
            provider: "claude".into(),
            model: "sonnet".into(),
            model_configured: "sonnet".into(),
            model_detected: None,
            model_source: "unknown".into(),
            is_temp: false,
            state: "sleeping".into(),
            stop_reason: Some(crate::lifecycle::StopReason::Sleeping),
            sleep_at: Some("2026-12-20T10:00:00Z".into()),
            handed_off_to: None,
            pause_reasons: vec![],
            breaker_level: BreakerLevel::None,
            context_pct: None,
            cost_usd: None,
            budget: FleetBudget::new(1, None),
            limit: FleetAgentLimit::default(),
            inbox_waiting: 0,
            queue_depth: 0,
            last_active: None,
            last_tool: None,
            skip_permissions: false,
        };
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["state"], "sleeping");
        assert_eq!(v["stopReason"], "sleeping");
        assert_eq!(v["sleepAt"], "2026-12-20T10:00:00Z");
        assert!(v.get("handedOffTo").is_none());
    }
}
