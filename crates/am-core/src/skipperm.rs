//! Skip-permissions setting per provider and model (Feature 21, milestone 13).
//!
//! Kept in `app.json` under the key [`KEY`], apart from the provider settings so that "Reset to
//! defaults" on a provider never touches it. One rule covers first run, old files and new models:
//! a provider/model pair with no saved value is **skip (true)**.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The `app.json` key that holds this setting.
pub const KEY: &str = "skipPermissions";
/// Current schema number.
pub const SCHEMA: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipPermissions {
    #[serde(default)]
    pub schema: u32,
    /// provider -> model -> skip
    #[serde(default)]
    pub providers: BTreeMap<String, BTreeMap<String, bool>>,
}

/// Trim a model string the way it is used as a key.
fn key(model: &str) -> &str {
    model.trim()
}

impl SkipPermissions {
    /// The saved value; a missing provider or model is `true` (F21.2, F21.4).
    pub fn get(&self, provider: &str, model: &str) -> bool {
        self.providers
            .get(provider)
            .and_then(|m| m.get(key(model)))
            .copied()
            .unwrap_or(true)
    }

    /// Whether a value is saved for the pair.
    pub fn has(&self, provider: &str, model: &str) -> bool {
        self.providers
            .get(provider)
            .is_some_and(|m| m.contains_key(key(model)))
    }

    pub fn set(&mut self, provider: &str, model: &str, skip: bool) {
        self.schema = SCHEMA;
        self.providers
            .entry(provider.to_owned())
            .or_default()
            .insert(key(model).to_owned(), skip);
    }

    /// Write `true` for a pair only if it has no entry. Returns true when something was added.
    pub fn set_if_missing(&mut self, provider: &str, model: &str) -> bool {
        if self.has(provider, model) {
            return false;
        }
        self.set(provider, model, true);
        true
    }

    /// Add every (provider, model) pair of `known` that has no entry, as `true`. Never changes an
    /// existing entry. Returns true when something was added.
    pub fn seed(&mut self, known: &[(&str, Vec<String>)]) -> bool {
        let mut added = false;
        for (p, models) in known {
            for m in models {
                added |= self.set_if_missing(p, m);
            }
        }
        if self.schema != SCHEMA {
            self.schema = SCHEMA;
            added = true;
        }
        added
    }

    /// Read from the `extra` keys of `app.json`. A missing key is the default; see
    /// [`SkipPermissions::from_extra_checked`] for what happens to bad values.
    pub fn from_extra(extra: &Map<String, Value>) -> Self {
        Self::from_extra_checked(extra).0
    }

    /// Like [`from_extra`](Self::from_extra), but also returns the problems found and whether the
    /// key was readable at all. A bad value drops only that one entry (it then resolves as the
    /// default, skip); every valid entry is kept. When the key is not an object at all, nothing
    /// can be kept and the flag is false: the caller must not write the map back over the file.
    pub fn from_extra_checked(extra: &Map<String, Value>) -> (Self, Vec<String>, bool) {
        let mut warnings = Vec::new();
        let Some(v) = extra.get(KEY) else {
            return (Self::default(), warnings, true);
        };
        let Some(obj) = v.as_object() else {
            warnings.push(format!("{KEY} is not an object; kept as it is"));
            return (Self::default(), warnings, false);
        };
        let mut out = Self {
            schema: obj
                .get("schema")
                .and_then(Value::as_u64)
                .map(|n| n as u32)
                .unwrap_or(0),
            ..Self::default()
        };
        match obj.get("providers") {
            None => {}
            Some(Value::Object(provs)) => {
                for (p, models) in provs {
                    let Some(models) = models.as_object() else {
                        warnings.push(format!("{KEY}: provider `{p}` is not an object; dropped"));
                        continue;
                    };
                    for (m, val) in models {
                        match val.as_bool() {
                            Some(b) => {
                                out.providers
                                    .entry(p.clone())
                                    .or_default()
                                    .insert(m.clone(), b);
                            }
                            None => warnings
                                .push(format!("{KEY}: `{p}`/`{m}` is not true or false; dropped")),
                        }
                    }
                }
            }
            Some(_) => warnings.push(format!("{KEY}: providers is not an object; dropped")),
        }
        (out, warnings, true)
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
    fn one_bad_value_keeps_the_other_entries() {
        let mut extra = Map::new();
        extra.insert(
            KEY.into(),
            json!({"schema":1,"providers":{"claude":{"sonnet-5.5":false,"opus-5.5":"no"},"codex":7}}),
        );
        let (s, warn, readable) = SkipPermissions::from_extra_checked(&extra);
        assert!(readable);
        assert!(
            !s.get("claude", "sonnet-5.5"),
            "the saved false must survive"
        );
        assert!(!s.has("claude", "opus-5.5"));
        assert_eq!(warn.len(), 2, "{warn:?}");
        assert!(!SkipPermissions::from_extra(&extra).get("claude", "sonnet-5.5"));
    }

    #[test]
    fn a_key_that_is_not_an_object_is_unreadable() {
        let mut extra = Map::new();
        extra.insert(KEY.into(), json!("junk"));
        let (_, warn, readable) = SkipPermissions::from_extra_checked(&extra);
        assert!(!readable);
        assert_eq!(warn.len(), 1);
    }

    #[test]
    fn missing_is_true() {
        let s = SkipPermissions::default();
        assert!(s.get("claude", "opus-5.5"));
        assert!(s.get("nope", ""));
    }

    #[test]
    fn set_and_get_trims_model() {
        let mut s = SkipPermissions::default();
        s.set("claude", " sonnet-5.5 ", false);
        assert!(!s.get("claude", "sonnet-5.5"));
        assert!(s.get("claude", "opus-5.5"));
        assert!(s.get("gemini", "sonnet-5.5"));
        assert_eq!(s.schema, SCHEMA);
    }

    #[test]
    fn seed_adds_missing_and_keeps_false() {
        let mut s = SkipPermissions::default();
        s.set("claude", "a", false);
        let added = s.seed(&[
            ("claude", vec!["a".into(), "b".into()]),
            ("custom", vec![String::new()]),
        ]);
        assert!(added);
        assert!(!s.get("claude", "a"));
        assert!(s.has("claude", "b") && s.get("claude", "b"));
        assert!(s.has("custom", ""));
        // second run changes nothing
        assert!(!s.seed(&[("claude", vec!["a".into(), "b".into()])]));
        assert!(!s.get("claude", "a"));
    }

    #[test]
    fn from_extra_roundtrip_and_bad_json() {
        let mut s = SkipPermissions::default();
        s.set("antigravity", "x", false);
        let mut extra = Map::new();
        extra.insert(KEY.into(), s.to_value());
        assert_eq!(SkipPermissions::from_extra(&extra), s);
        assert_eq!(
            extra[KEY],
            json!({"schema":1,"providers":{"antigravity":{"x":false}}})
        );
        extra.insert(KEY.into(), json!("junk"));
        assert_eq!(
            SkipPermissions::from_extra(&extra),
            SkipPermissions::default()
        );
        assert_eq!(
            SkipPermissions::from_extra(&Map::new()),
            SkipPermissions::default()
        );
    }
}
