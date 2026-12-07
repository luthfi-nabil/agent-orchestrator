//! "Ignore limit" setting per provider and model (board L1, 2026-11-19).
//!
//! Kept in `app.json` under [`KEY`], beside the skip-permissions setting. A pair with no saved value
//! is **off** (false): an agent whose model has reached its usage limit is not started. Turning it
//! on lets agents of that model start (and run) although the limit is reached.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The `app.json` key that holds this setting.
pub const KEY: &str = "ignoreLimit";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IgnoreLimit {
    /// provider -> model -> ignore
    #[serde(default)]
    pub providers: BTreeMap<String, BTreeMap<String, bool>>,
}

impl IgnoreLimit {
    /// The saved value; a missing provider or model is `false`.
    pub fn get(&self, provider: &str, model: &str) -> bool {
        self.providers
            .get(provider)
            .and_then(|m| m.get(model.trim()))
            .copied()
            .unwrap_or(false)
    }

    pub fn set(&mut self, provider: &str, model: &str, ignore: bool) {
        self.providers
            .entry(provider.to_owned())
            .or_default()
            .insert(model.trim().to_owned(), ignore);
    }

    /// Read from the `extra` keys of `app.json`; a missing or bad key is the default (all off) and
    /// a bad entry drops only itself.
    pub fn from_extra(extra: &Map<String, Value>) -> Self {
        let mut out = Self::default();
        let Some(provs) = extra
            .get(KEY)
            .and_then(|v| v.get("providers"))
            .and_then(Value::as_object)
        else {
            return out;
        };
        for (p, models) in provs {
            for (m, v) in models.as_object().into_iter().flatten() {
                if let Some(b) = v.as_bool() {
                    out.set(p, m, b);
                }
            }
        }
        out
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_is_off_and_a_set_value_round_trips() {
        let mut s = IgnoreLimit::default();
        assert!(!s.get("claude", "opus-5.5"));
        s.set("claude", " opus-5.5 ", true);
        assert!(s.get("claude", "opus-5.5"));
        assert!(!s.get("claude", "sonnet-5.5"));
        let mut extra = Map::new();
        extra.insert(KEY.into(), s.to_value());
        assert_eq!(IgnoreLimit::from_extra(&extra), s);
    }

    #[test]
    fn a_bad_entry_drops_only_itself() {
        let mut extra = Map::new();
        extra.insert(
            KEY.into(),
            json!({"providers":{"claude":{"a":true,"b":"yes"},"codex":7}}),
        );
        let s = IgnoreLimit::from_extra(&extra);
        assert!(s.get("claude", "a"));
        assert!(!s.get("claude", "b"));
        assert!(IgnoreLimit::from_extra(&Map::new()).providers.is_empty());
    }
}
