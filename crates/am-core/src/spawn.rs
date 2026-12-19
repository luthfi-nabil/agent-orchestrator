//! Spawn requests: the orchestrator (or any agent) asks the app to start a temp.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnRequest {
    /// The job the temp does. Required.
    pub objective: String,
    /// Folder the temp works in (the repo for an isolated temp). Required.
    pub cwd: PathBuf,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    /// Override of the provider's launch command.
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// Run in its own git worktree. Default true.
    #[serde(default)]
    pub isolate: Option<bool>,
    #[serde(default)]
    pub token_cap: Option<u64>,
    /// Only `false` has an effect (run with prompts); `true` is ignored (F21.3d).
    #[serde(default)]
    pub skip_permissions: Option<bool>,
}

impl SpawnRequest {
    pub fn parse(text: &str) -> Result<Self> {
        let r: SpawnRequest =
            crate::message::from_str_tolerant(text.trim_start_matches('\u{feff}'))
                .map_err(|e| Error::Invalid(format!("bad spawn request JSON: {e}")))?;
        if r.objective.trim().is_empty() {
            return Err(Error::Invalid("`objective` is required".into()));
        }
        if r.cwd.as_os_str().is_empty() {
            return Err(Error::Invalid("`cwd` is required".into()));
        }
        if !r.cwd.is_dir() {
            return Err(Error::Invalid(format!(
                "`cwd` does not exist: {}",
                r.cwd.display()
            )));
        }
        Ok(r)
    }

    pub fn isolate(&self) -> bool {
        self.isolate.unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_required_and_defaults() {
        let d = crate::testutil::tempdir();
        let j = format!(
            r#"{{"objective":"do it","cwd":{}}}"#,
            serde_json::to_string(&d).unwrap()
        );
        let r = SpawnRequest::parse(&j).unwrap();
        assert!(r.isolate());
        assert!(r.name.is_none());
    }

    #[test]
    fn rejects_missing_fields() {
        let d = crate::testutil::tempdir();
        let cwd = serde_json::to_string(&d).unwrap();
        assert!(SpawnRequest::parse(&format!(r#"{{"objective":"","cwd":{cwd}}}"#)).is_err());
        assert!(SpawnRequest::parse(r#"{"objective":"x"}"#).is_err());
        assert!(SpawnRequest::parse(r#"{"objective":"x","cwd":"Z:/no/such"}"#).is_err());
        assert!(SpawnRequest::parse("{").is_err());
        let off = SpawnRequest::parse(&format!(
            r#"{{"objective":"x","cwd":{cwd},"isolate":false}}"#
        ))
        .unwrap();
        assert!(!off.isolate());
    }
}
