//! Agent requests: the orchestrator asks the app to clear, restart, start or create a
//! (non-temp) agent by dropping one JSON file into `agent-requests/`.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentAction {
    /// Reset the agent's context (saves nothing itself; the agent keeps its memory files).
    Clear,
    /// Stop and start the agent's process again (resumes the session where the CLI can).
    Restart,
    /// Start an agent that is not running; an archived one is restored first.
    Start,
    /// Create a new, permanent agent and start it.
    Create,
    /// Hand off a worker's or temp's job to another existing or new agent (M23d, workers only).
    Handoff,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRequest {
    pub action: AgentAction,
    /// Target agent id or display name (clear, restart, start, handoff source).
    #[serde(default)]
    pub agent: Option<String>,
    /// Existing target agent id or display name for `handoff` (M23d). Omit to create a new agent.
    #[serde(default)]
    pub to: Option<String>,
    /// Optional handoff note (M23d).
    #[serde(default)]
    pub note: Option<String>,
    /// Move eligible queue & inbox items during `handoff` (default true, M23d).
    #[serde(default = "default_true")]
    pub carry_queue: bool,
    /// Reassign open cards & open `humanQA` during `handoff` (default true, M23d).
    #[serde(default = "default_true")]
    pub carry_cards: bool,
    /// Ask alive/awake/unpaused source for a summary first during `handoff` (default false, M23d).
    #[serde(default)]
    pub summarize: bool,
    // The fields below are for `create` (and new-target `handoff`).
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub goal: Option<String>,
    #[serde(default)]
    pub command: Option<String>,
    /// Only `false` has an effect (run with prompts); `true` is ignored (F21.3d).
    #[serde(default)]
    pub skip_permissions: Option<bool>,
}

impl AgentRequest {
    pub fn parse(text: &str) -> Result<Self> {
        let r: AgentRequest =
            crate::message::from_str_tolerant(text.trim_start_matches('\u{feff}'))
                .map_err(|e| Error::Invalid(format!("bad agent request JSON: {e}")))?;
        match r.action {
            AgentAction::Create => {
                if r.name.as_deref().is_none_or(|n| n.trim().is_empty()) {
                    return Err(Error::Invalid("`name` is required for create".into()));
                }
                match &r.cwd {
                    Some(c) if c.is_dir() => {}
                    Some(c) => {
                        return Err(Error::Invalid(format!(
                            "`cwd` does not exist: {}",
                            c.display()
                        )))
                    }
                    None => return Err(Error::Invalid("`cwd` is required for create".into())),
                }
            }
            AgentAction::Handoff => {
                if r.agent.as_deref().is_none_or(|a| a.trim().is_empty()) {
                    return Err(Error::Invalid(
                        "`agent` (source id or name) is required for handoff".into(),
                    ));
                }
                let has_to = r.to.as_deref().is_some_and(|t| !t.trim().is_empty());
                if !has_to {
                    if r.name.as_deref().is_none_or(|n| n.trim().is_empty()) {
                        return Err(Error::Invalid(
                            "`to` (existing target) or `name` + `cwd` (new target) is required for handoff"
                                .into(),
                        ));
                    }
                    match &r.cwd {
                        Some(c) if c.is_dir() => {}
                        Some(c) => {
                            return Err(Error::Invalid(format!(
                                "`cwd` does not exist: {}",
                                c.display()
                            )))
                        }
                        None => {
                            return Err(Error::Invalid(
                                "`cwd` is required when creating a new handoff target".into(),
                            ))
                        }
                    }
                }
            }
            _ => {
                if r.agent.as_deref().is_none_or(|a| a.trim().is_empty()) {
                    return Err(Error::Invalid(
                        "`agent` (id or name) is required for clear, restart and start".into(),
                    ));
                }
            }
        }
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_each_action() {
        let c = AgentRequest::parse(r#"{"action":"clear","agent":"ann"}"#).unwrap();
        assert_eq!(c.action, AgentAction::Clear);
        assert!(AgentRequest::parse(r#"{"action":"restart","agent":"Ann"}"#).is_ok());
        assert!(AgentRequest::parse(r#"{"action":"start","agent":"ann"}"#).is_ok());
        let h = AgentRequest::parse(r#"{"action":"handoff","agent":"ann","to":"bob"}"#).unwrap();
        assert_eq!(h.action, AgentAction::Handoff);
        assert!(h.carry_queue);
        assert!(h.carry_cards);
        assert!(!h.summarize);
        let d = crate::testutil::tempdir();
        let j = format!(
            r#"{{"action":"create","name":"Bob","cwd":{}}}"#,
            serde_json::to_string(&d).unwrap()
        );
        assert_eq!(
            AgentRequest::parse(&j).unwrap().name.as_deref(),
            Some("Bob")
        );
        let hj = format!(
            r#"{{"action":"handoff","agent":"ann","name":"Bob2","cwd":{},"carryQueue":false}}"#,
            serde_json::to_string(&d).unwrap()
        );
        let hr = AgentRequest::parse(&hj).unwrap();
        assert_eq!(hr.action, AgentAction::Handoff);
        assert!(!hr.carry_queue);
        assert!(hr.carry_cards);
    }

    #[test]
    fn rejects_bad_requests() {
        assert!(AgentRequest::parse(r#"{"action":"clear"}"#).is_err());
        assert!(AgentRequest::parse(r#"{"action":"clear","agent":" "}"#).is_err());
        assert!(AgentRequest::parse(r#"{"action":"explode","agent":"a"}"#).is_err());
        assert!(AgentRequest::parse(r#"{"action":"create","name":"x"}"#).is_err());
        assert!(
            AgentRequest::parse(r#"{"action":"create","cwd":"Z:/no/such","name":"x"}"#).is_err()
        );
        assert!(AgentRequest::parse(r#"{"action":"handoff","to":"bob"}"#).is_err());
        assert!(AgentRequest::parse(r#"{"action":"handoff","agent":"ann"}"#).is_err());
        assert!(AgentRequest::parse("{").is_err());
    }
}
