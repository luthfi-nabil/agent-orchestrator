//! Skip-permissions resolution at launch (Feature 21, milestone 13; plan-m13.md 2.3).

use am_core::registry::{AgentRecord, PermissionMode};
use am_core::skipperm::SkipPermissions;

/// Where the resolved value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipSource {
    /// The agent's own override.
    Agent,
    /// The provider/model setting.
    Setting,
}

/// `override` wins; otherwise the setting of the agent's provider and model. An empty model is
/// looked up under `default_model` (the provider's default), else under `""`.
pub fn resolve(
    rec: &AgentRecord,
    setting: &SkipPermissions,
    default_model: &str,
) -> (bool, SkipSource) {
    if let Some(v) = rec.skip_permissions {
        return (v, SkipSource::Agent);
    }
    let provider = crate::provider_screen::canonical(&rec.provider);
    let model = model_key(&rec.model, default_model);
    (setting.get(&provider, &model), SkipSource::Setting)
}

/// The model string used as the setting key.
pub fn model_key(model: &str, default_model: &str) -> String {
    let m = model.trim();
    if m.is_empty() {
        default_model.trim().to_owned()
    } else {
        m.to_owned()
    }
}

/// The record the adapters see: `Bypass` when skipping, else the saved mode (never `Bypass`,
/// which only a pre-migration file could still hold).
pub fn launch_record(rec: &AgentRecord, skip: bool) -> AgentRecord {
    let mut r = rec.clone();
    r.permission_mode = if skip {
        PermissionMode::Bypass
    } else if rec.permission_mode == PermissionMode::Bypass {
        PermissionMode::Ask
    } else {
        rec.permission_mode
    };
    r
}

/// Flags that switch permission prompts off in a provider CLI. A request's own `command` may not
/// carry them: only the resolved skip value adds a flag, at launch (M13-2).
const SKIP_FLAGS: &[&str] = &[
    "--dangerously-skip-permissions",
    "--dangerously-bypass-approvals-and-sandbox",
    "--yolo",
    "--force",
    "--auto",
];
/// Flags that take a value which turns prompts off: (flag, value).
const SKIP_VALUE_FLAGS: &[(&str, &str)] = &[
    ("--permission-mode", "bypassPermissions"),
    ("--approval-mode", "yolo"),
];

/// Remove known skip flags from a command line. Returns the cleaned command and the flags removed.
pub fn strip_skip_flags(command: &str) -> (String, Vec<String>) {
    let toks: Vec<&str> = command.split_whitespace().collect();
    let mut keep: Vec<&str> = Vec::new();
    let mut removed = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        if SKIP_FLAGS.contains(&t) {
            removed.push(t.to_owned());
        } else if let Some((f, v)) = SKIP_VALUE_FLAGS.iter().find(|(f, v)| {
            t.eq_ignore_ascii_case(&format!("{f}={v}"))
                || (t == *f && toks.get(i + 1).is_some_and(|n| n.eq_ignore_ascii_case(v)))
        }) {
            removed.push(format!("{f} {v}"));
            if t == *f {
                i += 1;
            }
        } else {
            keep.push(t);
        }
        i += 1;
    }
    // keep the original text when nothing was removed (quoting and spacing intact)
    if removed.is_empty() {
        (command.to_owned(), removed)
    } else {
        (keep.join(" "), removed)
    }
}

impl crate::floor::Floor {
    /// M13-2: a request's `command` without any skip flag; what was removed is logged.
    pub(crate) fn request_command(
        &self,
        command: Option<&String>,
        agent: Option<&str>,
        via: &str,
    ) -> Option<String> {
        let c = command?;
        let (clean, removed) = strip_skip_flags(c);
        if !removed.is_empty() {
            self.log(
                am_core::eventlog::EventKind::Settings,
                agent,
                serde_json::json!({ "event": "skip_request_ignored", "via": via, "stripped": removed }),
            );
        }
        Some(clean)
    }

    /// F21.3d: what a request may set. `Some(false)` pins the agent to prompts; `true` is ignored
    /// and logged (an agent can tighten permissions, never loosen them); `None` follows its own
    /// provider and model, not the spawner's value (F21.3c).
    pub(crate) fn request_skip(
        &self,
        asked: Option<bool>,
        agent: Option<&str>,
        via: &str,
    ) -> Option<bool> {
        match asked {
            Some(false) => Some(false),
            Some(true) => {
                self.log(
                    am_core::eventlog::EventKind::Settings,
                    agent,
                    serde_json::json!({ "event": "skip_request_ignored", "via": via }),
                );
                None
            }
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_every_known_skip_flag() {
        let (c, r) = strip_skip_flags("claude --dangerously-skip-permissions --model x");
        assert_eq!((c.as_str(), r.len()), ("claude --model x", 1));
        let (c, r) = strip_skip_flags("codex --dangerously-bypass-approvals-and-sandbox");
        assert_eq!((c.as_str(), r.len()), ("codex", 1));
        let (c, _) = strip_skip_flags("claude --permission-mode bypassPermissions -p");
        assert_eq!(c, "claude -p");
        let (c, _) = strip_skip_flags("gemini --approval-mode=yolo --yolo");
        assert_eq!(c, "gemini");
        let (c, r) = strip_skip_flags("claude   --permission-mode plan");
        assert_eq!(
            (c.as_str(), r.len()),
            ("claude   --permission-mode plan", 0)
        );
    }

    fn rec(provider: &str, model: &str, ov: Option<bool>, mode: PermissionMode) -> AgentRecord {
        AgentRecord {
            id: "a".into(),
            name: "a".into(),
            cwd: ".".into(),
            provider: provider.into(),
            model: model.into(),
            role: String::new(),
            goal: String::new(),
            archived: false,
            is_temp: false,
            permission_mode: mode,
            parent: None,
            branch: None,
            token_cap: None,
            command: None,
            allow_api_keys: false,
            skip_permissions: ov,
            duty: String::new(),
            created_at: String::new(),
            ..Default::default()
        }
    }

    #[test]
    fn setting_and_override() {
        let mut s = SkipPermissions::default();
        s.set("claude", "sonnet-5.5", false);
        let r = rec("claude", "sonnet-5.5", None, PermissionMode::Ask);
        assert_eq!(resolve(&r, &s, ""), (false, SkipSource::Setting));
        let r = rec("claude", "opus-5.5", None, PermissionMode::Ask);
        assert_eq!(resolve(&r, &s, ""), (true, SkipSource::Setting));
        let r = rec("claude", "sonnet-5.5", Some(true), PermissionMode::Ask);
        assert_eq!(resolve(&r, &s, ""), (true, SkipSource::Agent));
        let r = rec("claude", "opus-5.5", Some(false), PermissionMode::Ask);
        assert_eq!(resolve(&r, &s, ""), (false, SkipSource::Agent));
    }

    #[test]
    fn empty_model_uses_default_model() {
        let mut s = SkipPermissions::default();
        s.set("antigravity", "gemini-3-pro", false);
        let r = rec("antigravity", "", None, PermissionMode::Ask);
        assert!(!resolve(&r, &s, "gemini-3-pro").0);
        assert!(resolve(&r, &s, "").0);
        // provider names are matched in their canonical form
        let r = rec("agy", "gemini-3-pro", None, PermissionMode::Ask);
        assert!(!resolve(&r, &s, "").0);
    }

    #[test]
    fn launch_record_modes() {
        let r = rec("claude", "m", None, PermissionMode::AcceptEdits);
        assert_eq!(
            launch_record(&r, true).permission_mode,
            PermissionMode::Bypass
        );
        assert_eq!(
            launch_record(&r, false).permission_mode,
            PermissionMode::AcceptEdits
        );
        let b = rec("claude", "m", None, PermissionMode::Bypass);
        assert_eq!(
            launch_record(&b, false).permission_mode,
            PermissionMode::Ask
        );
    }
}
